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
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotInGitRepository { .. } => None,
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
