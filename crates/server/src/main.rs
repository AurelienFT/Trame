//! The `trame-server` binary.
//!
//! Configuration, from the environment:
//!
//! - `TRAME_DATABASE_URL`: the Postgres database, for example
//!   `postgres://trame:trame@127.0.0.1:4003/postgres`. Required.
//! - `TRAME_PORT`: the port to listen on. Defaults to 4002.
//!
//! It listens on this machine only (`127.0.0.1`), and that is not
//! configurable yet: the API has no sign-in, so anyone who can reach it can
//! act as anyone.

use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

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

    let database = Database::at(&url)?;
    database.migrate()?;

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(address).await?;
        eprintln!("trame-server: listening on http://{address}, this machine only");
        trame_server::http::serve(listener, Arc::new(database)).await
    })?;
    Ok(())
}
