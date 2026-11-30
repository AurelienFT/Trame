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
//!
//! It listens on this machine only (`127.0.0.1`), and that is not
//! configurable yet: there is no TLS, no real email, and any signed-in
//! caller can reach any project.

use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

use trame_server::accounts::{LogMailer, Mailer};
use trame_server::http::App;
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
        accounts: database,
        mailer,
    };

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(address).await?;
        eprintln!("trame-server: listening on http://{address}, this machine only");
        trame_server::http::serve(listener, app).await
    })?;
    Ok(())
}
