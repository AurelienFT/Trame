//! The `trame` binary.

mod error;
mod git;
mod intent;
mod project;

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use trame_core::{IntentId, IntentKind};

use error::CliError;
use git::Git;
use intent::Viewer;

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
    /// Run the MCP server on standard input and output, for an agent.
    Mcp,
    /// Work with intents: a feature or fix, its reason and its criteria.
    #[command(subcommand)]
    Intent(IntentCommand),
}

#[derive(Debug, Subcommand)]
enum IntentCommand {
    /// Propose a new intent. It needs a person's approval.
    Propose {
        /// Short title.
        #[arg(long)]
        title: String,
        /// Why this is worth doing.
        #[arg(long)]
        reason: String,
        /// This intent fixes a bug.
        #[arg(long)]
        fix: bool,
    },
    /// Add a checkable criterion to an intent.
    Criterion {
        /// The intent's number.
        id: u64,
        /// The statement to check.
        statement: String,
    },
    /// List every intent with its approval and progress.
    List,
    /// Show an intent and the state of each criterion.
    Show {
        /// The intent's number.
        id: u64,
    },
    /// Approve an intent and its criteria. Only a person can.
    Approve {
        /// The intent's number.
        id: u64,
    },
    /// Check that an intent is done. Exits with 1 if it is not.
    Validate {
        /// The intent's number.
        id: u64,
    },
}

/// Asks a yes/no question on the terminal. Anything but "y" or "yes" is no.
fn ask(summary: &str) -> bool {
    print!("{summary}\nApprove this intent and these criteria? [y/N] ");
    if std::io::stdout().flush().is_err() {
        return false;
    }
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

fn run_intent(command: IntentCommand) -> Result<ExitCode, CliError> {
    let cwd = current_dir()?;
    let (root, mut store) = project::open(&cwd)?;
    let git = Git::new(&root);
    let out = match command {
        IntentCommand::Propose { title, reason, fix } => {
            let kind = if fix {
                IntentKind::Fix
            } else {
                IntentKind::Feature
            };
            intent::propose(store.as_mut(), kind, &title, &reason, &git.person()?)?
        }
        IntentCommand::Criterion { id, statement } => intent::add_criterion(
            store.as_mut(),
            IntentId::new(id),
            &statement,
            &git.person()?,
        )?,
        IntentCommand::List => intent::list(store.as_ref(), &Viewer::new(&git)?)?,
        IntentCommand::Show { id } => {
            intent::show(store.as_ref(), &Viewer::new(&git)?, IntentId::new(id))?
        }
        IntentCommand::Approve { id } => {
            // An agent running this through a shell has no terminal. This is
            // a guardrail, not a proof of identity.
            if !std::io::stdin().is_terminal() {
                return Err(CliError::NeedsTerminal {
                    action: "approve an intent",
                });
            }
            intent::approve(store.as_mut(), IntentId::new(id), &git.person()?, ask)?
        }
        IntentCommand::Validate { id } => {
            let (out, done) =
                intent::validate(store.as_ref(), &Viewer::new(&git)?, IntentId::new(id))?;
            print!("{out}");
            return Ok(if done {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
    };
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

fn current_dir() -> Result<std::path::PathBuf, CliError> {
    std::env::current_dir().map_err(|source| CliError::Io {
        path: ".".into(),
        source,
    })
}

fn run(cli: Cli) -> Result<ExitCode, CliError> {
    match cli.command {
        Command::Init => {
            print!("{}", project::init(&current_dir()?)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp => {
            let (root, mut store) = project::open(&current_dir()?)?;
            let git = Git::new(&root);
            let stdin = std::io::stdin().lock();
            let stdout = std::io::stdout().lock();
            trame_mcp::serve(stdin, stdout, store.as_mut(), &git).map_err(|source| {
                CliError::Io {
                    path: "standard input/output".into(),
                    source,
                }
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Intent(command) => run_intent(command),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
