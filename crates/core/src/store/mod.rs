//! Storage. The [`Store`] trait is what the rest of Trame talks to; the
//! domain logic never sees SQL. `SqliteStore` is the local backend
//! (decision 0001), behind the `sqlite` cargo feature. A hosted version
//! implements the same trait on a server (decision 0004).
//!
//! Every write goes through the domain types first, so the rules they
//! enforce hold whatever the backend. A write that breaks a rule stores
//! nothing.

#[cfg(feature = "sqlite")]
mod sqlite;

use std::fmt;

use crate::{Actor, Decision, Error, Intent, IntentId, IntentKind, Signal};

#[cfg(feature = "sqlite")]
pub use sqlite::SqliteStore;

/// Why a storage operation failed.
#[derive(Debug)]
pub enum StoreError {
    /// A domain rule refused the operation. Nothing was stored.
    Rule(Error),
    /// No object of this kind has this identifier.
    NotFound {
        /// The kind of object, in plain words.
        what: &'static str,
        /// The identifier that was looked up.
        id: u64,
    },
    /// The database was written by a newer version of Trame.
    SchemaTooNew {
        /// Schema version found in the database.
        found: u32,
        /// Highest schema version this build understands.
        supported: u32,
    },
    /// Stored data does not satisfy the domain rules or cannot be decoded.
    Corrupt(String),
    /// The backend failed (I/O, locking, SQL).
    Backend(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule(e) => write!(f, "{e}"),
            Self::NotFound { what, id } => write!(f, "no {what} with id {id}"),
            Self::SchemaTooNew { found, supported } => write!(
                f,
                "the database uses schema version {found}, this version of Trame only \
                 understands up to {supported}; update Trame"
            ),
            Self::Corrupt(detail) => write!(f, "stored data is not valid: {detail}"),
            Self::Backend(e) => write!(f, "storage failed: {e}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rule(e) => Some(e),
            Self::Backend(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

impl From<Error> for StoreError {
    fn from(e: Error) -> Self {
        Self::Rule(e)
    }
}

/// Where project state is kept. Identifiers are allocated by the store.
///
/// Plans, runs and proofs are added in a following change.
pub trait Store {
    /// Files a signal.
    fn file_signal(&mut self, summary: &str, source: &Actor) -> Result<Signal, StoreError>;

    /// Every signal, oldest first.
    fn signals(&self) -> Result<Vec<Signal>, StoreError>;

    /// Proposes an intent. It starts pending.
    fn propose_intent(
        &mut self,
        kind: IntentKind,
        title: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError>;

    /// Adds a criterion to an intent and returns the intent as it now stands.
    fn propose_criterion(
        &mut self,
        intent: IntentId,
        statement: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError>;

    /// Records a person's approval and returns the intent as it now stands.
    fn approve_intent(&mut self, intent: IntentId, by: &Actor) -> Result<Intent, StoreError>;

    /// One intent with its criteria and approval state.
    fn intent(&self, id: IntentId) -> Result<Intent, StoreError>;

    /// Every intent, oldest first.
    fn intents(&self) -> Result<Vec<Intent>, StoreError>;

    /// Records a decision.
    fn record_decision(
        &mut self,
        title: &str,
        choice: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Decision, StoreError>;

    /// Every decision, oldest first.
    fn decisions(&self) -> Result<Vec<Decision>, StoreError>;
}
