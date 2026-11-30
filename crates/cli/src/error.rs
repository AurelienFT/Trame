//! What can go wrong in the command-line tool, in words for the person
//! running it.

use std::fmt;
use std::path::PathBuf;

use trame_core::StoreError;

/// A command failed.
#[derive(Debug)]
pub enum CliError {
    /// The command was run outside a git repository.
    NotInGitRepository {
        /// Where the search for a repository started.
        start: PathBuf,
    },
    /// A file or directory could not be read or written.
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The project's state could not be read or written.
    Store(StoreError),
    /// `trame init` has not been run in this repository.
    NotInitialised {
        /// The repository root.
        root: PathBuf,
    },
    /// git does not know who the person is.
    NoIdentity,
    /// The command needs a person at a terminal and there is none.
    NeedsTerminal {
        /// What was attempted.
        action: &'static str,
    },
    /// A git command failed.
    Git(String),
    /// A configuration file exists but cannot be used as it is.
    InvalidConfig {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInGitRepository { start } => write!(
                f,
                "{} is not inside a git repository. Trame ties every proof to a commit, \
                 so run `git init` first.",
                start.display()
            ),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Store(e) => write!(f, "{e}"),
            Self::NotInitialised { root } => write!(
                f,
                "Trame is not set up in {}. Run `trame init` first.",
                root.display()
            ),
            Self::NoIdentity => write!(
                f,
                "git does not know your name. Set it with `git config user.name \"Your Name\"`."
            ),
            Self::NeedsTerminal { action } => write!(
                f,
                "only a person can {action}, so this command must be run in a terminal \
                 and answered by hand."
            ),
            Self::Git(message) => write!(f, "{message}"),
            Self::InvalidConfig { path, reason } => write!(
                f,
                "{} was left untouched: {reason}. Fix it and run the command again.",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotInGitRepository { .. }
            | Self::NotInitialised { .. }
            | Self::NoIdentity
            | Self::NeedsTerminal { .. }
            | Self::Git(_)
            | Self::InvalidConfig { .. } => None,
            Self::Io { source, .. } => Some(source),
            Self::Store(e) => Some(e),
        }
    }
}

impl From<StoreError> for CliError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
