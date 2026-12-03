//! Tramed core: the work graph, project memory and proofs.
//!
//! This crate must not depend on any other Tramed crate, nor on UI or network
//! code. That independence keeps the UI choice reversible.
//!
//! Storage sits behind the [`Store`] trait. The local SQLite backend is
//! behind the `sqlite` cargo feature (on by default); without it the crate
//! has no dependency and builds for the browser.
//!
//! The types here enforce the rules that do not depend on storage:
//! only a person approves an intent, an author never raises its own proof
//! level, the host (not the author) decides what level a proof reaches, and
//! internal codes never leak into user-facing labels.

pub mod actor;
pub mod archive;
pub mod commit;
pub mod decision;
pub mod error;
pub mod id;
pub mod intent;
pub mod level;
pub mod path;
pub mod plan;
pub mod proof;
pub mod replay;
pub mod run;
pub mod signal;
pub mod snapshot;
pub mod status;
pub mod store;
pub mod time;
pub mod verdict;

pub use actor::{Actor, ActorKind};
pub use archive::Archive;
pub use commit::CommitSha;
pub use decision::Decision;
pub use error::Error;
pub use id::{CriterionId, DecisionId, IntentId, PlanId, ProofId, RunId, SignalId, StepId};
pub use intent::{Approval, Criterion, Intent, IntentKind};
pub use level::Level;
pub use path::RepoPath;
pub use plan::{Plan, Step};
pub use proof::{Evidence, Proof, ProofProposal};
pub use run::Run;
pub use signal::Signal;
pub use status::{Basis, CriterionStatus, criterion_status};
#[cfg(feature = "sqlite")]
pub use store::SqliteStore;
pub use store::{StepDraft, Store, StoreError};
pub use time::Moment;
pub use verdict::Verdict;

/// Returns `value` trimmed, or [`Error::EmptyField`] if nothing is left.
pub(crate) fn non_empty(field: &'static str, value: impl Into<String>) -> Result<String, Error> {
    let value = value.into();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(Error::EmptyField(field))
    } else {
        Ok(trimmed.to_owned())
    }
}
