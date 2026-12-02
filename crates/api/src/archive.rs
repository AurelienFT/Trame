//! A whole project on the wire, to move one started on a machine to the
//! server. The same rows as [`tramed_core::archive`], with dates as seconds
//! since 1970.
//!
//! Like the other wire types these enforce nothing. The server's store
//! does: it takes an archive into a new project only, and refuses whole one
//! that breaks a rule.

use serde::{Deserialize, Serialize};
use tramed_core::Moment;
use tramed_core::archive as core;

/// Creates a project from what a local database holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProject {
    /// The new project's name.
    pub name: String,
    /// What it starts with.
    pub archive: Archive,
}

/// One side of a conversion between a wire value and a domain value.
trait Cross<T> {
    fn cross(self) -> T;
}

macro_rules! same {
    ($($ty:ty),*) => {$(
        impl Cross<$ty> for $ty {
            fn cross(self) -> $ty {
                self
            }
        }
    )*};
}
same!(
    String,
    u64,
    u32,
    Option<String>,
    Option<u64>,
    Vec<String>,
    Vec<u64>
);

impl Cross<u64> for Moment {
    fn cross(self) -> u64 {
        self.unix_seconds()
    }
}

impl Cross<Moment> for u64 {
    fn cross(self) -> Moment {
        Moment::from_unix_seconds(self)
    }
}

/// A wire struct with the fields of the domain struct of the same name,
/// and the conversion both ways.
macro_rules! rows {
    ($($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident: $ty:ty,)* })*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
        pub struct $name {
            $($(#[$field_doc])* pub $field: $ty,)*
        }

        impl Cross<$name> for core::$name {
            fn cross(self) -> $name {
                $name { $($field: self.$field.cross(),)* }
            }
        }

        impl Cross<core::$name> for $name {
            fn cross(self) -> core::$name {
                core::$name { $($field: self.$field.cross(),)* }
            }
        }

        impl Cross<Vec<$name>> for Vec<core::$name> {
            fn cross(self) -> Vec<$name> {
                self.into_iter().map(Cross::cross).collect()
            }
        }

        impl Cross<Vec<core::$name>> for Vec<$name> {
            fn cross(self) -> Vec<core::$name> {
                self.into_iter().map(Cross::cross).collect()
            }
        }
    )*};
}

rows! {
    /// A project's facts, oldest first in each list. A list left out is
    /// empty.
    Archive {
        /// Signals.
        #[serde(default)]
        signals: Vec<SignalRow>,
        /// Intents, each with its criteria.
        #[serde(default)]
        intents: Vec<IntentRow>,
        /// Decisions.
        #[serde(default)]
        decisions: Vec<DecisionRow>,
        /// Plans, each with its steps.
        #[serde(default)]
        plans: Vec<PlanRow>,
        /// Runs.
        #[serde(default)]
        runs: Vec<RunRow>,
        /// Proofs.
        #[serde(default)]
        proofs: Vec<ProofRow>,
    }

    /// Who acted: `person`, `agent` or `integration`, and a name.
    Who {
        /// The kind's code.
        kind: String,
        /// The name.
        name: String,
    }

    /// A signal.
    SignalRow {
        /// Its number.
        id: u64,
        /// What was noticed.
        summary: String,
        /// Who filed it.
        source: Who,
        /// When, in seconds since 1970.
        recorded_at: u64,
    }

    /// An intent and its criteria. Approvals do not travel.
    IntentRow {
        /// Its number.
        id: u64,
        /// `feature`, `fix` or `chore`.
        kind: String,
        /// Its title.
        title: String,
        /// Why it exists.
        reason: String,
        /// Who proposed it.
        proposed_by: Who,
        /// When.
        recorded_at: u64,
        /// Its criteria, oldest first.
        #[serde(default)]
        criteria: Vec<CriterionRow>,
    }

    /// A criterion.
    CriterionRow {
        /// Its number, counted in the project.
        id: u64,
        /// The checkable statement.
        statement: String,
        /// Who proposed it.
        proposed_by: Who,
        /// When.
        recorded_at: u64,
    }

    /// A decision.
    DecisionRow {
        /// Its number.
        id: u64,
        /// What was decided on.
        title: String,
        /// What was chosen.
        choice: String,
        /// Why.
        reason: String,
        /// Who recorded it.
        author: Who,
        /// When.
        recorded_at: u64,
    }

    /// A plan and its steps.
    PlanRow {
        /// Its number.
        id: u64,
        /// The intent it is for.
        intent: u64,
        /// Who wrote it.
        author: Who,
        /// When.
        recorded_at: u64,
        /// Its steps, in order.
        steps: Vec<StepRow>,
    }

    /// A step of a plan.
    StepRow {
        /// Its number, counted in the project.
        id: u64,
        /// Its place in the plan, from 0.
        position: u32,
        /// Its title.
        title: String,
        /// The steps of the same plan it waits for.
        #[serde(default)]
        depends_on: Vec<u64>,
    }

    /// A run.
    RunRow {
        /// Its number.
        id: u64,
        /// Who did the work.
        author: Who,
        /// The branch, if known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// The agent session, if there was one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        /// When it started.
        recorded_at: u64,
        /// What it worked on. The latest is the one that counts.
        #[serde(default)]
        assignments: Vec<AssignmentRow>,
        /// When it ended and was picked up again, in order.
        #[serde(default)]
        events: Vec<RunEventRow>,
    }

    /// What a run was said to work on.
    AssignmentRow {
        /// The intent.
        intent: u64,
        /// The step of one of its plans, if given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
        /// When.
        recorded_at: u64,
    }

    /// A run ended, or was picked up again.
    RunEventRow {
        /// `ended` or `resumed`.
        kind: String,
        /// Why it ended. Absent when it resumed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// When.
        recorded_at: u64,
    }

    /// A proof.
    ProofRow {
        /// Its number.
        id: u64,
        /// The criterion it is about.
        criterion: u64,
        /// The full commit it was played at.
        commit: String,
        /// The verdict's code.
        verdict: String,
        /// The level its author claimed.
        claimed_level: String,
        /// Who attached it.
        author: Who,
        /// When it was played.
        recorded_at: u64,
        /// Its evidence, oldest first.
        evidence: Vec<EvidenceRow>,
        /// The files it depends on.
        #[serde(default)]
        paths: Vec<String>,
    }

    /// One piece of evidence.
    EvidenceRow {
        /// `claim`, `code_citation`, `test`, `reproduction` or
        /// `fix_confirmed`.
        kind: String,
        /// The note, explanation, test name or report.
        detail: String,
        /// Where the cited code is. Only for a code citation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        location: Option<String>,
        /// Who added it.
        added_by: Who,
        /// When.
        recorded_at: u64,
    }
}

impl From<core::Archive> for Archive {
    fn from(archive: core::Archive) -> Self {
        archive.cross()
    }
}

impl From<Archive> for core::Archive {
    fn from(archive: Archive) -> Self {
        archive.cross()
    }
}
