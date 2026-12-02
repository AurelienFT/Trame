//! Tramed's MCP server: the tools an agent calls from inside the user's own
//! Claude Code session. Tramed itself never calls a model (decision 0004).
//!
//! Three layers, so the transport can change without touching the tools:
//!
//! - [`tools`]: what each tool does, against a [`tramed_core::Store`].
//! - [`protocol`]: the MCP messages (JSON-RPC 2.0), one message in, at most
//!   one out.
//! - [`serve`]: the stdio transport, one JSON message per line.
//!
//! A hosted version keeps `tools` and replaces the transport.

pub mod protocol;
pub mod tools;

use std::io::{BufRead, Write};

use tramed_core::{CommitSha, RepoPath, Store};

pub use protocol::Session;

/// The repository the server works in. Implemented with git by the program
/// that runs on the machine holding the repository.
pub trait Repository {
    /// The commit currently checked out. `None` when there is no commit yet.
    /// `Err` carries the reason in plain words.
    fn head(&self) -> Result<Option<CommitSha>, String>;

    /// The current branch, if any.
    fn branch(&self) -> Option<String>;

    /// The files with changes that are not in the current commit, new files
    /// included. `Err` when the repository's state cannot be read.
    fn uncommitted(&self) -> Result<Vec<RepoPath>, String>;
}

/// Serves MCP over a line-based stream until the input ends: one JSON
/// message per line in, one per line out. Nothing else is written to
/// `output`, which is what the stdio transport requires.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    store: &mut dyn Store,
    repo: &dyn Repository,
) -> std::io::Result<()> {
    let mut session = Session::new();
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = session.handle_line(&line, store, repo) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}
