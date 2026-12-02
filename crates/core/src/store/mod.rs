//! Storage. The [`Store`] trait is what the rest of Tramed talks to; the
//! domain logic never sees SQL. `SqliteStore` is the local backend
//! (decision 0001), behind the `sqlite` cargo feature. A hosted version
//! implements the same trait on a server (decision 0004).
//!
//! Every write goes through the domain types first, so the rules they
//! enforce hold whatever the backend. A write that breaks a rule stores
//! nothing.

#[cfg(feature = "sqlite")]
mod sqlite;
#[cfg(any(test, feature = "store-suite"))]
pub mod suite;

use std::fmt;

use crate::{
    Actor, CriterionId, Decision, Error, Evidence, Intent, IntentId, IntentKind, Plan, PlanId,
    Proof, ProofId, ProofProposal, Run, RunId, Signal, StepId,
};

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
    /// The database was written by a newer version of Tramed.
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
                "the database uses schema version {found}, this version of Tramed only \
                 understands up to {supported}; update Tramed"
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

/// A step to put in a new plan. The store allocates its identifier, so
/// dependencies are given as positions in the list of drafts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDraft {
    /// Short title.
    pub title: String,
    /// Positions, in the same list, of the steps that must be done first.
    pub depends_on: Vec<usize>,
}

/// Where project state is kept. Identifiers are allocated by the store.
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

    /// Writes a plan for an intent. An intent can get several plans over
    /// time; the latest is the current one.
    fn write_plan(
        &mut self,
        intent: IntentId,
        author: &Actor,
        steps: &[StepDraft],
    ) -> Result<Plan, StoreError>;

    /// One plan with its steps.
    fn plan(&self, id: PlanId) -> Result<Plan, StoreError>;

    /// Every plan of an intent, oldest first.
    fn plans_for(&self, intent: IntentId) -> Result<Vec<Plan>, StoreError>;

    /// Starts a run. What it works on can be given later with
    /// [`Store::assign_run`], because a run recorded by a hook does not know
    /// yet.
    fn start_run(
        &mut self,
        author: &Actor,
        branch: Option<&str>,
        session: Option<&str>,
    ) -> Result<Run, StoreError>;

    /// Says what a run works on. The step, if given, must belong to a plan
    /// of the intent. The latest assignment is the one that counts.
    fn assign_run(
        &mut self,
        run: RunId,
        intent: IntentId,
        step: Option<StepId>,
    ) -> Result<Run, StoreError>;

    /// Records that a run ended, and why.
    fn end_run(&mut self, run: RunId, reason: &str) -> Result<Run, StoreError>;

    /// Records that an ended run was picked up again.
    fn resume_run(&mut self, run: RunId) -> Result<Run, StoreError>;

    /// The latest run recorded for an agent session, if any.
    fn run_for_session(&self, session: &str) -> Result<Option<Run>, StoreError>;

    /// One run.
    fn run(&self, id: RunId) -> Result<Run, StoreError>;

    /// Every run, oldest first.
    fn runs(&self) -> Result<Vec<Run>, StoreError>;

    /// Accepts a proof proposal. The store, as the host, grants the level.
    fn attach_proof(&mut self, proposal: ProofProposal) -> Result<Proof, StoreError>;

    /// Someone other than the author adds stronger evidence to a proof.
    fn raise_proof(
        &mut self,
        proof: ProofId,
        evidence: Evidence,
        by: &Actor,
    ) -> Result<Proof, StoreError>;

    /// One proof.
    fn proof(&self, id: ProofId) -> Result<Proof, StoreError>;

    /// Every proof of a criterion, oldest first.
    fn proofs_for(&self, criterion: CriterionId) -> Result<Vec<Proof>, StoreError>;
}
