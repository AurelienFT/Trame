//! The `trame` binary.

mod claude_code;
mod error;
mod git;
mod hook;
mod intent;
mod project;

use std::io::{BufRead, IsTerminal, Read, Write};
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
    /// Connect this repository to Claude Code.
    #[command(subcommand, name = "claude-code")]
    ClaudeCode(ClaudeCodeCommand),
    /// Called by Claude Code hooks. Not meant to be run by hand.
    #[command(subcommand, hide = true)]
    Hook(HookCommand),
    /// Work with intents: a feature or fix, its reason and its criteria.
    #[command(subcommand)]
    Intent(IntentCommand),
}

#[derive(Debug, Subcommand)]
enum ClaudeCodeCommand {
    /// Add the Trame MCP server and session hooks to this repository's
    /// Claude Code configuration.
    Install {
        /// How Claude Code should run Trame.
        #[arg(long, default_value = "trame")]
        command: String,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
enum HookCommand {
    /// A Claude Code session started.
    SessionStart,
    /// A Claude Code session ended.
    SessionEnd,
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
        #[arg(long, conflicts_with = "chore")]
        fix: bool,
        /// This intent is upkeep with no change in behaviour.
        #[arg(long)]
        chore: bool,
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
        IntentCommand::Propose {
            title,
            reason,
            fix,
            chore,
        } => {
            let kind = match (fix, chore) {
                (true, _) => IntentKind::Fix,
                (_, true) => IntentKind::Chore,
                _ => IntentKind::Feature,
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

/// Runs a hook. A hook must never get in the way of the session it is
/// attached to: outside a Trame project it does nothing, and any failure is
/// reported on standard error without failing.
fn run_hook(command: HookCommand) {
    let outcome = (|| -> Result<Option<String>, CliError> {
        let start = match std::env::var_os("CLAUDE_PROJECT_DIR") {
            Some(dir) => std::path::PathBuf::from(dir),
            None => current_dir()?,
        };
        let (root, mut store) = match project::open(&start) {
            Ok(opened) => opened,
            Err(CliError::NotInitialised { .. } | CliError::NotInGitRepository { .. }) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let mut text = String::new();
        // Unreadable input is treated as no input.
        let _ = std::io::stdin().lock().read_to_string(&mut text);
        let input = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        match command {
            HookCommand::SessionStart => {
                let branch = trame_mcp::Repository::branch(&Git::new(&root));
                hook::session_start(store.as_mut(), branch.as_deref(), &input)
            }
            HookCommand::SessionEnd => hook::session_end(store.as_mut(), &input).map(|()| None),
        }
    })();
    match outcome {
        Ok(Some(context)) => println!("{context}"),
        Ok(None) => {}
        Err(e) => eprintln!("trame: this session was not recorded: {e}"),
    }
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
        Command::ClaudeCode(ClaudeCodeCommand::Install { command }) => {
            let root = project::find_root(&current_dir()?)?;
            print!("{}", claude_code::install(&root, &command)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Hook(command) => {
            run_hook(command);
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
