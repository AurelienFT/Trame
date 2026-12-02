//! The `trame-server` binary.
//!
//! Configuration, from the environment:
//!
//! - `TRAME_DATABASE_URL`: the Postgres database, for example
//!   `postgres://trame:trame@127.0.0.1:4003/postgres`. Required.
//! - `TRAME_PORT`: the port to listen on. Defaults to 4002.
//! - `TRAME_SIGN_IN_CODES`: how a sign-in code reaches a person. The only
//!   value is `log`, which writes the code to this process's log instead of
//!   sending an email. Required, so that nobody runs that by accident:
//!   whoever reads the log can sign in as anyone.
//! - `TRAME_HOST`: the address to listen on. Defaults to `127.0.0.1`, this
//!   machine only. The server has no TLS: listen on another address only
//!   inside a container or behind a proxy that is itself reachable from
//!   this machine only, or that adds TLS.
//! - `TRAME_COOKIES`: set to `plain-http` to let a browser's session cookie
//!   travel without TLS. For development with a browser that does not take
//!   `127.0.0.1` for safe. Without it the cookie is marked `Secure`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

use trame_server::accounts::{LogMailer, Mailer};
use trame_server::http::{App, Cookies};
use trame_server::postgres::Database;

const DEFAULT_PORT: u16 = 4002;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("trame-server: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("TRAME_DATABASE_URL")
        .map_err(|_| "set TRAME_DATABASE_URL to the Postgres database to use")?;
    let port = match std::env::var("TRAME_PORT") {
        Ok(port) => port
            .parse()
            .map_err(|_| format!("TRAME_PORT must be a port number, not `{port}`"))?,
        Err(_) => DEFAULT_PORT,
    };

    let host: IpAddr = match std::env::var("TRAME_HOST") {
        Ok(host) => host
            .parse()
            .map_err(|_| format!("TRAME_HOST must be an IP address, not `{host}`"))?,
        Err(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    let cookies = match std::env::var("TRAME_COOKIES").as_deref() {
        Ok("plain-http") => Cookies::PlainHttp,
        Ok(other) => {
            return Err(format!("TRAME_COOKIES can only be `plain-http`, not `{other}`").into());
        }
        Err(_) => Cookies::Secure,
    };

    let mailer: Arc<dyn Mailer> = match std::env::var("TRAME_SIGN_IN_CODES").as_deref() {
        Ok("log") => Arc::new(LogMailer),
        _ => {
            return Err(
                "this server cannot send email yet. Set TRAME_SIGN_IN_CODES=log to write \
                 sign-in codes to its log instead; for development only"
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
    };

    let address = SocketAddr::from((host, port));
    let reach = if host.is_loopback() {
        "this machine only"
    } else {
        "without TLS: keep it behind a proxy"
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(address).await?;
        eprintln!("trame-server: listening on http://{address}, {reach}");
        trame_server::http::serve(listener, app).await
    })?;
    Ok(())
}
