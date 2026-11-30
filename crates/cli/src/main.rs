//! The `trame` binary.

mod error;
mod project;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use error::CliError;

/// Ship what you meant.
#[derive(Debug, Parser)]
#[command(name = "trame", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Set up Trame in the current git repository.
    Init,
}

fn run(cli: Cli) -> Result<(), CliError> {
    let cwd = std::env::current_dir().map_err(|source| CliError::Io {
        path: ".".into(),
        source,
    })?;
    match cli.command {
        Command::Init => {
            print!("{}", project::init(&cwd)?);
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
