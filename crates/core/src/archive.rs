//! Everything a project records, as the rows a store keeps: to move a
//! project from one store to another without losing who did what, or when.
//!
//! The ordinary way into a store dates each fact with the store's clock and
//! numbers it. An archive carries the numbers and the dates the facts
//! already have. So a store only takes one into an empty project, and reads
//! every object back through the domain types before keeping anything: an
//! archive that breaks a rule is refused whole.
//!
//! **Approvals are left out on purpose.** A local database is a file anyone
//! can write to, and only a person, signed in, approves an intent. An
//! intent that was approved arrives waiting, and is approved again.
//!
//! Kinds, verdicts and levels are the codes both stores keep (`feature`,
//! `established`, `T2`…). Dates are to the second.

use crate::Moment;

/// A project's facts, oldest first in each list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Archive {
    /// Signals.
    pub signals: Vec<SignalRow>,
    /// Intents, each with its criteria.
    pub intents: Vec<IntentRow>,
    /// Decisions.
    pub decisions: Vec<DecisionRow>,
    /// Plans, each with its steps.
    pub plans: Vec<PlanRow>,
    /// Runs, each with what it worked on and when it ended or resumed.
    pub runs: Vec<RunRow>,
    /// Proofs, each with its evidence and the paths it depends on.
    pub proofs: Vec<ProofRow>,
}

impl Archive {
    /// Whether the archive holds nothing.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// Who acted: `person`, `agent` or `integration`, and a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// The kind's code.
    pub kind: String,
    /// The name.
    pub name: String,
}

/// A signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalRow {
    /// Its number.
    pub id: u64,
    /// What was noticed.
    pub summary: String,
    /// Who filed it.
    pub source: Who,
    /// When.
    pub recorded_at: Moment,
}

/// An intent and its criteria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentRow {
    /// Its number.
    pub id: u64,
    /// `feature`, `fix` or `chore`.
    pub kind: String,
    /// Its title.
    pub title: String,
    /// Why it exists.
    pub reason: String,
    /// Who proposed it.
    pub proposed_by: Who,
    /// When.
    pub recorded_at: Moment,
    /// Its criteria, oldest first.
    pub criteria: Vec<CriterionRow>,
}

/// A criterion. Its number is counted in the project, not in the intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionRow {
    /// Its number.
    pub id: u64,
    /// The checkable statement.
    pub statement: String,
    /// Who proposed it.
    pub proposed_by: Who,
    /// When.
    pub recorded_at: Moment,
}

/// A decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionRow {
    /// Its number.
    pub id: u64,
    /// What was decided on.
    pub title: String,
    /// What was chosen.
    pub choice: String,
    /// Why.
    pub reason: String,
    /// Who recorded it.
    pub author: Who,
    /// When.
    pub recorded_at: Moment,
}

/// A plan and its steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRow {
    /// Its number.
    pub id: u64,
    /// The intent it is for.
    pub intent: u64,
    /// Who wrote it.
    pub author: Who,
    /// When.
    pub recorded_at: Moment,
    /// Its steps, in order.
    pub steps: Vec<StepRow>,
}

/// A step of a plan. Its number is counted in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    /// Its number.
    pub id: u64,
    /// Its place in the plan, from 0.
    pub position: u32,
    /// Its title.
    pub title: String,
    /// The steps of the same plan it waits for.
    pub depends_on: Vec<u64>,
}

/// A run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    /// Its number.
    pub id: u64,
    /// Who did the work.
    pub author: Who,
    /// The branch, if known.
    pub branch: Option<String>,
    /// The agent session, if there was one.
    pub session: Option<String>,
    /// When it started.
    pub recorded_at: Moment,
    /// What it worked on. The latest is the one that counts.
    pub assignments: Vec<AssignmentRow>,
    /// When it ended and was picked up again, in order.
    pub events: Vec<RunEventRow>,
}

/// What a run was said to work on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentRow {
    /// The intent.
    pub intent: u64,
    /// The step of one of its plans, if given.
    pub step: Option<u64>,
    /// When.
    pub recorded_at: Moment,
}

/// A run ended, or was picked up again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEventRow {
    /// `ended` or `resumed`.
    pub kind: String,
    /// Why it ended. Absent when it resumed.
    pub reason: Option<String>,
    /// When.
    pub recorded_at: Moment,
}

/// A proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofRow {
    /// Its number.
    pub id: u64,
    /// The criterion it is about.
    pub criterion: u64,
    /// The full commit it was played at.
    pub commit: String,
    /// The verdict's code.
    pub verdict: String,
    /// The level its author claimed. The granted level is worked out from
    /// the evidence each time the proof is read.
    pub claimed_level: String,
    /// Who attached it.
    pub author: Who,
    /// When it was played.
    pub recorded_at: Moment,
    /// Its evidence, oldest first. The first is its author's.
    pub evidence: Vec<EvidenceRow>,
    /// The files it depends on.
    pub paths: Vec<String>,
}

/// One piece of evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRow {
    /// `claim`, `code_citation`, `test`, `reproduction` or `fix_confirmed`.
    pub kind: String,
    /// The note, explanation, test name or report.
    pub detail: String,
    /// Where the cited code is. Only for a code citation.
    pub location: Option<String>,
    /// Who added it.
    pub added_by: Who,
    /// When.
    pub recorded_at: Moment,
}
