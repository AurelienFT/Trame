//! A project as the server sends it to a client that shows it.
//!
//! It holds what the server records and nothing else. The facts nothing
//! records yet (where an intent came from, its zone, its delivery, what a
//! run is doing, triage proposals) are not sent as empty values: they are
//! not on the wire at all, and the domain's snapshot built from this one
//! marks them absent (decision 0007).

use serde::{Deserialize, Serialize};

use crate::{Decision, Intent, InvalidData, Level, Plan, Proof, Run, Signal, Verdict};

/// One project, as it stands when the server answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The project's name.
    pub name: String,
    /// After how many days a proof behind a "Done" is due to be played
    /// again. Absent when the project asks for no such reminder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_again_after_days: Option<u32>,
    /// Intents, in the order they were proposed.
    pub intents: Vec<IntentEntry>,
    /// Every proof, oldest first.
    pub proofs: Vec<Proof>,
    /// Every run, oldest first.
    pub runs: Vec<Run>,
    /// Recorded decisions, oldest first.
    pub decisions: Vec<Decision>,
    /// Signals, oldest first.
    pub signals: Vec<Signal>,
    /// The state of every criterion, derived by the server from the proofs
    /// above. A client that shares the domain's code derives the same; one
    /// that does not can read it here.
    pub criteria: Vec<CriterionState>,
}

/// An intent and the plan in force for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentEntry {
    /// The intent, with its criteria and approval.
    pub intent: Intent,
    /// Its latest plan, once someone wrote one.
    #[serde(default)]
    pub plan: Option<Plan>,
}

/// The derived state of one criterion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionState {
    /// The criterion.
    pub criterion: u64,
    /// The verdict.
    pub verdict: Verdict,
    /// The level reached. Absent without a proof.
    #[serde(default)]
    pub level: Option<Level>,
    /// The proof that decides, with the commit it was played at and when:
    /// a state is never given without how old it is. Absent without a
    /// proof.
    #[serde(default)]
    pub decided_by: Option<DecidedBy>,
}

/// The proof that decides a criterion's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecidedBy {
    /// The proof.
    pub proof: u64,
    /// The commit it was played at.
    pub commit: String,
    /// When it was played: seconds since 1970-01-01 00:00:00 UTC.
    pub recorded_at: u64,
}

fn decided_by(status: &tramed_core::CriterionStatus) -> Option<DecidedBy> {
    match status.basis() {
        tramed_core::Basis::NoProof => None,
        tramed_core::Basis::Proof {
            proof,
            commit,
            recorded_at,
        } => Some(DecidedBy {
            proof: proof.get(),
            commit: commit.as_str().to_owned(),
            recorded_at: recorded_at.unix_seconds(),
        }),
    }
}

fn states(snapshot: &tramed_core::snapshot::Snapshot) -> Vec<CriterionState> {
    snapshot
        .intents
        .iter()
        .flat_map(|entry| entry.intent.criteria())
        .map(|criterion| {
            let status = snapshot.status(criterion.id());
            CriterionState {
                criterion: criterion.id().get(),
                verdict: status.verdict().into(),
                level: status.level().map(Level::from),
                decided_by: decided_by(&status),
            }
        })
        .collect()
}

impl From<&tramed_core::snapshot::Snapshot> for Snapshot {
    /// Keeps the recorded facts and derives the criteria's states. Facts a
    /// server does not record are left behind.
    fn from(snapshot: &tramed_core::snapshot::Snapshot) -> Self {
        Self {
            name: snapshot.project.name.clone(),
            play_again_after_days: snapshot.project.play_again_after_days,
            intents: snapshot
                .intents
                .iter()
                .map(|entry| IntentEntry {
                    intent: (&entry.intent).into(),
                    plan: entry.plan.as_ref().map(Plan::from),
                })
                .collect(),
            proofs: snapshot.proofs.iter().map(Proof::from).collect(),
            runs: snapshot.runs.iter().map(|e| Run::from(&e.run)).collect(),
            decisions: snapshot
                .decisions
                .iter()
                .map(|e| Decision::from(&e.decision))
                .collect(),
            signals: snapshot
                .signals
                .iter()
                .map(|e| Signal::from(&e.signal))
                .collect(),
            criteria: states(snapshot),
        }
    }
}

impl TryFrom<Snapshot> for tramed_core::snapshot::Snapshot {
    type Error = InvalidData;

    /// Rebuilds the domain's snapshot: recorded facts as sent, everything
    /// else absent. The states are derived again from the proofs; data
    /// whose stated states differ from them is refused, so that two
    /// clients cannot show two different states of one project.
    fn try_from(wire: Snapshot) -> Result<Self, InvalidData> {
        let mut intents = Vec::with_capacity(wire.intents.len());
        for entry in wire.intents {
            intents.push(tramed_core::snapshot::IntentEntry::recorded(
                entry.intent.try_into()?,
                entry.plan.map(TryInto::try_into).transpose()?,
            ));
        }
        let play_again_after_days = wire.play_again_after_days;
        let mut rebuilt = Self::recorded(
            &wire.name,
            intents,
            wire.proofs
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            wire.runs
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            wire.decisions
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            wire.signals
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
        );
        if states(&rebuilt) != wire.criteria {
            return Err(InvalidData::Inconsistent(
                "the states of the criteria do not follow from the proofs",
            ));
        }
        rebuilt.project.play_again_after_days = play_again_after_days;
        Ok(rebuilt)
    }
}
