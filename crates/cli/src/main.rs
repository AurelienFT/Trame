//! The `tramed` binary.

mod account;
mod ci;
mod claude_code;
mod config;
mod credentials;
mod error;
mod git;
mod hook;
mod intent;
mod project;

use std::io::{BufRead, IsTerminal, Read, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tramed_core::{IntentId, IntentKind, Moment};

use error::CliError;
use git::Git;
use project::Patience;

/// Ship what you meant.
#[derive(Debug, Parser)]
#[command(name = "tramed", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Set up Tramed in the current git repository. With `--server`,
    /// connect the repository to a project kept on that server.
    Init {
        /// The server's address. Without it the project is kept on this
        /// machine only, which is how Tramed itself is developed.
        #[arg(long)]
        server: Option<String>,
        /// Connect to this existing project.
        #[arg(long, requires = "server", conflicts_with = "new")]
        project: Option<u64>,
        /// Start a new project with this name and connect to it.
        #[arg(long, requires = "server")]
        new: Option<String>,
        /// The organisation the new project goes in, if you are in several.
        #[arg(long, requires = "new")]
        organisation: Option<u64>,
        /// Start the new project with what this repository recorded on this
        /// machine: intents, criteria, runs, proofs, decisions and signals,
        /// with their numbers, authors and dates. Approvals are not moved.
        #[arg(long, requires = "new", conflicts_with = "project")]
        import: bool,
    },
    /// Sign in to a server, once per machine.
    Login {
        /// The server's address. Defaults to the one this repository is
        /// connected to.
        #[arg(long)]
        server: Option<String>,
        /// Your email address. Asked for if not given.
        #[arg(long)]
        email: Option<String>,
    },
    /// End the sign-in kept on this machine.
    Logout {
        /// The server's address. Defaults to the one this repository is
        /// connected to.
        #[arg(long)]
        server: Option<String>,
    },
    /// Say who you are signed in as.
    Whoami {
        /// The server's address. Defaults to the one this repository is
        /// connected to.
        #[arg(long)]
        server: Option<String>,
    },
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
    /// For the project's CI.
    #[command(subcommand)]
    Ci(CiCommand),
}

#[derive(Debug, Subcommand)]
enum CiCommand {
    /// Tell the server which tests passed and failed at this commit, so
    /// that the proofs that name them are played again. Tramed runs no
    /// test: give it what your test tool wrote. Needs `TRAMED_TOKEN`.
    Report {
        /// A JUnit XML file. Can be given several times.
        #[arg(long, value_name = "FILE")]
        junit: Vec<std::path::PathBuf>,
        /// A file holding what `cargo test` printed. Can be given several
        /// times.
        #[arg(long, value_name = "FILE")]
        cargo_test: Vec<std::path::PathBuf>,
        /// The commit the tests ran on. Defaults to the one checked out.
        #[arg(long)]
        commit: Option<String>,
        /// The branch that commit is on. Defaults to what CI says, then to
        /// the branch checked out.
        #[arg(long)]
        branch: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ClaudeCodeCommand {
    /// Add the Tramed MCP server and session hooks to this repository's
    /// Claude Code configuration.
    Install {
        /// How Claude Code should run Tramed.
        #[arg(long, default_value = "tramed")]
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
    let (root, mut store) = project::open(&cwd, Patience::Command)?;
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
        IntentCommand::List => intent::list(store.as_ref())?,
        IntentCommand::Show { id } => {
            intent::show(store.as_ref(), IntentId::new(id), Moment::now())?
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
            let (out, done) = intent::validate(store.as_ref(), IntentId::new(id), Moment::now())?;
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
/// attached to: outside a Tramed project it does nothing, it waits for the
/// server a few seconds at most, and any failure is said without failing.
/// Nothing is kept to be sent later (decision 0005).
fn run_hook(command: HookCommand) {
    let outcome = (|| -> Result<Option<String>, CliError> {
        let start = match std::env::var_os("CLAUDE_PROJECT_DIR") {
            Some(dir) => std::path::PathBuf::from(dir),
            None => current_dir()?,
        };
        let (root, mut store) = match project::open(&start, Patience::Hook) {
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
                let branch = tramed_mcp::Repository::branch(&Git::new(&root));
                hook::session_start(store.as_mut(), branch.as_deref(), &input)
            }
            HookCommand::SessionEnd => hook::session_end(store.as_mut(), &input).map(|()| None),
        }
    })();
    match outcome {
        Ok(Some(context)) => println!("{context}"),
        Ok(None) => {}
        Err(e) => {
            let notice = format!("Tramed: this session is not recorded: {e}");
            eprintln!("{notice}");
            // What a starting session prints is added to its context: the
            // agent is told too, so it does not count on Tramed's tools.
            if matches!(command, HookCommand::SessionStart) {
                println!("{notice}");
            }
        }
    }
}

/// The server a command is about: the one named, or the one the current
/// repository is connected to.
fn server_named(given: Option<String>) -> Result<String, CliError> {
    if let Some(server) = given {
        return Ok(server);
    }
    let linked = project::find_root(&current_dir()?)
        .ok()
        .map(|root| config::link(&root))
        .transpose()?
        .flatten();
    linked.map(|link| link.url).ok_or(CliError::NoServer)
}

fn current_dir() -> Result<std::path::PathBuf, CliError> {
    std::env::current_dir().map_err(|source| CliError::Io {
        path: ".".into(),
        source,
    })
}

fn run(cli: Cli) -> Result<ExitCode, CliError> {
    match cli.command {
        Command::Init { server: None, .. } => {
            print!("{}", project::init(&current_dir()?)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Init {
            server: Some(server),
            project,
            new,
            organisation,
            import,
        } => {
            let choice = project::Choice {
                project,
                new,
                organisation,
                import,
            };
            let (text, connected) = project::connect(&current_dir()?, &server, &choice)?;
            print!("{text}");
            Ok(if connected {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Command::Ci(CiCommand::Report {
            junit,
            cargo_test,
            commit,
            branch,
        }) => {
            let asked = ci::Report {
                junit,
                cargo_test,
                commit,
                branch,
            };
            print!("{}", ci::report(&current_dir()?, asked)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Login { server, email } => {
            let server = server_named(server)?;
            let stdin = std::io::stdin();
            account::login(&server, email, &mut stdin.lock(), &mut std::io::stdout())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Logout { server } => {
            print!("{}", account::logout(&server_named(server)?)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Whoami { server } => {
            print!("{}", account::whoami(&server_named(server)?)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp => {
            let (root, mut store) = project::open(&current_dir()?, Patience::Command)?;
            let git = Git::new(&root);
            let stdin = std::io::stdin().lock();
            let stdout = std::io::stdout().lock();
            tramed_mcp::serve(stdin, stdout, store.as_mut(), &git).map_err(|source| {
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
