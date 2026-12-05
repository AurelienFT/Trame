//! The `tramed-server` binary.
//!
//! Configuration, from the environment:
//!
//! - `TRAMED_DATABASE_URL`: the Postgres database, for example
//!   `postgres://tramed:tramed@127.0.0.1:4003/postgres`. Required.
//! - `TRAMED_PORT`: the port to listen on. Defaults to 4002.
//! - `TRAMED_SIGN_IN_CODES`: how a sign-in code reaches a person. Required.
//!   - `email`: sent by email over SMTP. Needs `TRAMED_SMTP_URL`
//!     (`smtps://user:password@smtp.example.org`, or
//!     `smtp://…?tls=required`), `TRAMED_EMAIL_FROM`
//!     (`Tramed <sign-in@example.org>`) and `TRAMED_APP_URL`, the app's
//!     address (`https://tramed.example.org`), where the link in the
//!     message leads.
//!   - `log`: written to this process's log instead. For development only:
//!     whoever reads the log can sign in as anyone.
//! - `TRAMED_HOST`: the address to listen on. Defaults to `127.0.0.1`, this
//!   machine only. The server has no TLS: listen on another address only
//!   inside a container or behind a proxy that is itself reachable from
//!   this machine only, or that adds TLS.
//! - `TRAMED_COOKIES`: set to `plain-http` to let a browser's session cookie
//!   travel without TLS. For development with a browser that does not take
//!   `127.0.0.1` for safe. Without it the cookie is marked `Secure`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

use tramed_server::accounts::{LogMailer, Mailer};
use tramed_server::email::SmtpMailer;
use tramed_server::http::{App, Cookies};
use tramed_server::postgres::Database;

const DEFAULT_PORT: u16 = 4002;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tramed-server: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("TRAMED_DATABASE_URL")
        .map_err(|_| "set TRAMED_DATABASE_URL to the Postgres database to use")?;
    let port = match std::env::var("TRAMED_PORT") {
        Ok(port) => port
            .parse()
            .map_err(|_| format!("TRAMED_PORT must be a port number, not `{port}`"))?,
        Err(_) => DEFAULT_PORT,
    };

    let host: IpAddr = match std::env::var("TRAMED_HOST") {
        Ok(host) => host
            .parse()
            .map_err(|_| format!("TRAMED_HOST must be an IP address, not `{host}`"))?,
        Err(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    let cookies = match std::env::var("TRAMED_COOKIES").as_deref() {
        Ok("plain-http") => Cookies::PlainHttp,
        Ok(other) => {
            return Err(format!("TRAMED_COOKIES can only be `plain-http`, not `{other}`").into());
        }
        Err(_) => Cookies::Secure,
    };

    let mailer: Arc<dyn Mailer> = match std::env::var("TRAMED_SIGN_IN_CODES").as_deref() {
        Ok("log") => {
            eprintln!(
                "tramed-server: sign-in codes are written to this log. For development only: \
                 whoever reads it can sign in as anyone"
            );
            Arc::new(LogMailer)
        }
        Ok("email") => {
            let url = std::env::var("TRAMED_SMTP_URL").map_err(|_| {
                "set TRAMED_SMTP_URL to the SMTP server that sends the sign-in codes, for \
                 example smtps://user:password@smtp.example.org"
            })?;
            let from = std::env::var("TRAMED_EMAIL_FROM").map_err(|_| {
                "set TRAMED_EMAIL_FROM to the address the sign-in codes come from, for example \
                 Tramed <sign-in@example.org>"
            })?;
            let app = std::env::var("TRAMED_APP_URL").map_err(|_| {
                "set TRAMED_APP_URL to the app's address, where the link in the sign-in email \
                 leads, for example https://tramed.example.org"
            })?;
            Arc::new(SmtpMailer::new(&url, &from, &app)?)
        }
        _ => {
            return Err(
                "set TRAMED_SIGN_IN_CODES to `email` to send sign-in codes by email, or to \
                 `log` to write them to this server's log, for development only"
                    .into(),
            );
        }
    };

    let database = Arc::new(Database::at(&url)?);
    database.migrate()?;
    let app = App {
        projects: database.clone(),
        accounts: database.clone(),
        organisations: database,
        mailer,
        cookies,
        changes: Default::default(),
    };

    let address = SocketAddr::from((host, port));
    let reach = if host.is_loopback() {
        "this machine only"
    } else {
        "without TLS: keep it behind a proxy"
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        // The stream of changes sends a line every few seconds.
        .enable_time()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(address).await?;
        eprintln!("tramed-server: listening on http://{address}, {reach}");
        tramed_server::http::serve(listener, app, asked_to_stop()).await
    })?;
    eprintln!("tramed-server: stopped, every request received was answered");
    Ok(())
}

/// Completes when the process is asked to stop: `SIGTERM`, which is what
/// `docker stop` and a restart send, or Ctrl-C. If the signals cannot be
/// listened to, it never completes and the server runs until it is killed.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = terminate.recv() => {}
                    _ = tokio::signal::ctrl_c() => {}
                }
            }
            Err(_) => interrupted().await,
        }
    }
    #[cfg(not(unix))]
    interrupted().await;
    eprintln!("tramed-server: asked to stop, finishing the requests in progress");
}

async fn interrupted() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}
