//! The data-access seam.
//!
//! Screens read one [`Snapshot`] of a project through a [`ProjectClient`].
//! Today the only client is [`sample::SampleClient`], an in-memory dataset.
//! A client that talks to the Trame server replaces it later without touching
//! the screens.
//!
//! A snapshot holds the real `trame-core` objects. Some facts the screens
//! show are not modelled in `trame-core` yet (a run's state, time and cost,
//! deliveries, zones, where a signal came from). They live here, next to the
//! core object they describe, so it is easy to see what the core still has
//! to grow.

pub mod sample;

use std::fmt;

use trame_core::{
    Actor, Changes, CommitSha, CriterionId, CriterionStatus, Decision, History, Intent, IntentId,
    Level, Plan, Proof, RepoPath, Run, Signal, SignalId, StepId, criterion_status,
};

/// Why a snapshot could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The dataset breaks a rule of the domain.
    Domain(trame_core::Error),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(error) => write!(f, "the project data is not valid: {error}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<trame_core::Error> for ClientError {
    fn from(error: trame_core::Error) -> Self {
        Self::Domain(error)
    }
}

/// Where the screens get a project from.
pub trait ProjectClient {
    /// Everything the screens show, as it stands now.
    fn snapshot(&self) -> Result<Snapshot, ClientError>;
}

/// One project, as it stands at one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The project itself.
    pub project: Project,
    /// The commit the criteria are judged at.
    pub head: CommitSha,
    /// Intents, in the order they were proposed.
    pub intents: Vec<IntentEntry>,
    /// Every proof, oldest first.
    pub proofs: Vec<Proof>,
    /// Every run, oldest first.
    pub runs: Vec<RunEntry>,
    /// Recorded decisions, oldest first.
    pub decisions: Vec<DecisionEntry>,
    /// What proofs rely on without proving it.
    pub assumptions: Vec<Assumption>,
    /// Raw signals.
    pub signals: Vec<SignalEntry>,
    /// Signals grouped into proposals that wait for a person.
    pub proposals: Vec<Proposal>,
}

impl Snapshot {
    /// The intent with this identifier.
    pub fn intent(&self, id: IntentId) -> Option<&IntentEntry> {
        self.intents.iter().find(|entry| entry.intent.id() == id)
    }

    /// The derived state of a criterion at [`Snapshot::head`]. Derived by
    /// `trame-core` from the proofs; the UI never sets it.
    pub fn status(&self, criterion: CriterionId) -> CriterionStatus {
        let proofs: Vec<Proof> = self
            .proofs
            .iter()
            .filter(|proof| proof.criterion() == criterion)
            .cloned()
            .collect();
        criterion_status(&proofs, &self.head, &SameCommit)
    }

    /// The signal with this identifier.
    pub fn signal(&self, id: SignalId) -> Option<&SignalEntry> {
        self.signals.iter().find(|entry| entry.signal.id() == id)
    }
}

/// History for a snapshot whose proofs were all read at its head: only a
/// proof tied to another commit cannot be placed.
struct SameCommit;

impl History for SameCommit {
    fn changes(&self, from: &CommitSha, to: &CommitSha) -> Changes {
        if from == to {
            Changes::None
        } else {
            Changes::Unknown
        }
    }
}

/// The project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its name.
    pub name: String,
    /// How many agents have a session connected to it.
    pub agents_connected: usize,
}

/// An intent and what surrounds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentEntry {
    /// The intent, with its criteria and approval.
    pub intent: Intent,
    /// Where it came from.
    pub origin: Origin,
    /// Its plan, once someone wrote one.
    pub plan: Option<Plan>,
    /// The strictest policy of the zones its changes touch (decision 0002).
    pub zone: Option<Zone>,
    /// Set once the code is live.
    pub delivery: Option<Delivery>,
}

/// Where an intent came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Accepted from a triage proposal that merged this many signals.
    Signals(usize),
    /// Opened from an error seen in production.
    ProductionError,
    /// Written directly by whoever proposed it.
    Written,
    /// Proposed by its author while working on something else.
    DuringRun,
}

/// The policy that applies to an intent's changes (decision 0002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// The zone's path, as the project names it.
    pub path: RepoPath,
    /// The lowest level at which a criterion can show as done.
    pub min_level: Level,
    /// Whether a person must take part.
    pub person_check: bool,
}

/// Where and when the code went live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    /// Minutes since it shipped.
    pub minutes_ago: u32,
}

/// A run and what is known about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEntry {
    /// The run: author, intent, step, branch.
    pub run: Run,
    /// What the run is about, for a run that is not tied to a plan step.
    pub title: Option<String>,
    /// Where the run stands.
    pub state: RunState,
    /// Minutes spent, once it started.
    pub minutes: Option<u32>,
    /// Cost so far in cents, when the tool reports one.
    pub cost_cents: Option<u32>,
    /// The criterion its work is meant to back.
    pub serves: Option<CriterionId>,
    /// The signal it was started from, if any.
    pub from_signal: Option<SignalId>,
    /// What it is doing right now, in its own words.
    pub now: Option<String>,
    /// What it did so far, oldest first.
    pub activity: Vec<Activity>,
}

/// One thing a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// The time of day, as the session reported it.
    pub at: String,
    /// What happened. Backticks mark code.
    pub text: String,
}

impl RunEntry {
    /// Whether the run is in progress, paused included.
    pub fn is_live(&self) -> bool {
        matches!(self.state, RunState::Running | RunState::Paused { .. })
    }
}

/// Where a run stands. Derived from the session, never set by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    /// Working.
    Running,
    /// Waiting for a person to answer a question.
    Paused {
        /// What it asks.
        question: String,
        /// The answers it offers, if it offers any.
        options: Vec<String>,
    },
    /// Waiting for another step to finish.
    Queued {
        /// The step it waits for.
        behind: StepId,
        /// The file both steps touch, when that is why it waits.
        over: Option<RepoPath>,
    },
    /// Ended normally.
    Finished,
    /// Ended with failing tests.
    Stopped {
        /// How many tests fail.
        failing_tests: u32,
    },
}

/// A decision and where it was taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionEntry {
    /// The decision.
    pub decision: Decision,
    /// The intent it was recorded in, if any.
    pub intent: Option<IntentId>,
    /// Whether it is part of the memory given to every new run.
    pub in_memory: bool,
}

/// Something a criterion's proof takes for granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assumption {
    /// The criterion whose proof relies on it.
    pub criterion: CriterionId,
    /// What is assumed.
    pub statement: String,
    /// Who declared it.
    pub declared_by: Actor,
}

/// A raw signal and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalEntry {
    /// The signal.
    pub signal: Signal,
    /// The family of its source.
    pub channel: Channel,
    /// A short fact that came with it, such as an event count.
    pub detail: Option<String>,
}

/// The family a signal's source belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// An agent noticed it while working.
    Agents,
    /// It was seen in production.
    Production,
    /// A person reported it.
    People,
    /// An audit found it.
    Audit,
}

/// What a proposal would become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalKind {
    /// A bug fix.
    Fix,
    /// A new capability.
    Feature,
    /// Upkeep with no change in behaviour.
    Chore,
    /// A finding from an audit.
    AuditFinding,
}

/// Signals grouped into something a person can accept as an intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// What it would become.
    pub kind: ProposalKind,
    /// Short title.
    pub title: String,
    /// What is wrong or wanted, in a few sentences.
    pub summary: String,
    /// The signals merged into it.
    pub signals: Vec<SignalId>,
    /// Draft criteria, written by whoever grouped the signals.
    pub criteria: Vec<String>,
    /// The policy its changes would fall under (decision 0002).
    pub zone: Option<Zone>,
    /// How many times the same proposal was dismissed before.
    pub dismissed_before: u32,
}
