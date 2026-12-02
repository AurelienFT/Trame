//! What can go wrong in the command-line tool, in words for the person
//! running it.

use std::fmt;
use std::path::PathBuf;

use tramed_core::StoreError;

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
    /// `tramed init` has not been run in this repository.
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
    /// The repository is connected to a server the person has not signed
    /// in to on this machine.
    NotSignedIn {
        /// The server's address.
        server: String,
    },
    /// The command needs a server and none was named.
    NoServer,
    /// No place to keep a token: the machine does not say where the
    /// person's files are.
    NoHome,
    /// The server gave no answer to use, outside a project.
    Server(tramed_client::Failure),
    /// The repository could not be connected to an online project.
    Connect(String),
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
                "{} is not inside a git repository. Tramed ties every proof to a commit, \
                 so run `git init` first.",
                start.display()
            ),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Store(e) => match tramed_client::Failure::behind(e) {
                Some(failure) => write!(f, "{}", in_words(failure)),
                None => write!(f, "{e}"),
            },
            Self::NotSignedIn { server } => write!(
                f,
                "this repository is connected to {server} and you are not signed in to it \
                 on this machine. Run `tramed login`."
            ),
            Self::NoServer => write!(
                f,
                "say which server with `--server <address>`: this repository is not \
                 connected to one."
            ),
            Self::NoHome => write!(
                f,
                "there is nowhere to keep your sign-in on this machine. Set \
                 TRAMED_CONFIG_DIR to a directory of yours."
            ),
            Self::Server(failure) => write!(f, "{}", in_words(failure)),
            Self::Connect(reason) => write!(f, "{reason}"),
            Self::NotInitialised { root } => write!(
                f,
                "Tramed is not set up in {}. Run `tramed init` first.",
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

/// What the server said, with what the person can do about it.
fn in_words(failure: &tramed_client::Failure) -> String {
    use tramed_api::Problem;
    use tramed_client::Failure;
    match failure {
        Failure::Refused(refusal) => match &refusal.error {
            Problem::NotSignedIn => "the server does not accept your sign-in: it was ended, or \
                                     never made. Run `tramed login`."
                .to_owned(),
            Problem::NeedsSession { action } => format!(
                "only a person signed in themselves in the web app can {action}. It cannot \
                 be done from a terminal."
            ),
            _ => refusal.message.clone(),
        },
        other => other.to_string(),
    }
}

impl From<tramed_client::Failure> for CliError {
    fn from(failure: tramed_client::Failure) -> Self {
        Self::Server(failure)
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
            | Self::NotSignedIn { .. }
            | Self::NoServer
            | Self::NoHome
            | Self::Connect(_)
            | Self::InvalidConfig { .. } => None,
            Self::Server(failure) => Some(failure),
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

#[cfg(test)]
mod tests {
    use tramed_api::{Problem, Refusal};
    use tramed_client::Failure;

    use super::*;

    fn refused(problem: Problem) -> StoreError {
        Failure::Refused(Refusal::new(problem, "the server's own sentence")).into()
    }

    #[test]
    fn a_refused_sign_in_says_to_run_tramed_login() {
        let text = CliError::Store(refused(Problem::NotSignedIn)).to_string();
        assert!(text.contains("Run `tramed login`"), "{text}");
    }

    #[test]
    fn what_needs_a_person_in_the_web_app_says_so() {
        let problem = Problem::NeedsSession {
            action: "approve an intent".into(),
        };
        let text = CliError::Store(refused(problem)).to_string();
        assert!(
            text.contains("in the web app can approve an intent"),
            "{text}"
        );
        assert!(text.contains("cannot be done from a terminal"), "{text}");
    }

    #[test]
    fn other_refusals_and_a_silent_server_keep_their_own_words() {
        let text = CliError::Store(refused(Problem::NotAllowed)).to_string();
        assert_eq!(text, "the server's own sentence");
        let silent: StoreError =
            Failure::Unreachable("the server could not be reached".into()).into();
        assert_eq!(
            CliError::Store(silent).to_string(),
            "the server could not be reached"
        );
    }
}
