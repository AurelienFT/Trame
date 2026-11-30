//! What a client sends to change a project.
//!
//! Each write says who acts, as the local store's callers do. The server
//! reads that as a declaration and decides from the credential (decision
//! 0006): a token may say which agent wrote, or that the work was done by
//! hand, but never which person it is. A person's name in these fields is
//! replaced by the name of the account behind the credential.

use serde::{Deserialize, Serialize};

use crate::{Actor, Evidence, IntentKind, StepDraft};

/// Files a signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSignal {
    /// What was noticed.
    pub summary: String,
    /// Who or what files it.
    pub source: Actor,
}

/// Proposes an intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposeIntent {
    /// What it is for.
    pub kind: IntentKind,
    /// Short title.
    pub title: String,
    /// Why it is worth doing.
    pub reason: String,
    /// Who proposes it.
    pub by: Actor,
}

/// Adds a criterion to an intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposeCriterion {
    /// The statement.
    pub statement: String,
    /// Who proposes it.
    pub by: Actor,
}

/// Approves an intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproveIntent {
    /// Who approves. The domain refuses anyone but a person, and the server
    /// anyone not signed in themselves.
    pub by: Actor,
}

/// Records a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordDecision {
    /// What the decision is about.
    pub title: String,
    /// What was chosen.
    pub choice: String,
    /// Why.
    pub reason: String,
    /// Who records it.
    pub by: Actor,
}

/// Writes a plan for an intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritePlan {
    /// Who writes it.
    pub author: Actor,
    /// Its steps.
    pub steps: Vec<StepDraft>,
}

/// Starts a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRun {
    /// Who does the work.
    pub author: Actor,
    /// The git branch, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The agent session, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// Says what a run works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignRun {
    /// The intent.
    pub intent: u64,
    /// The plan step, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u64>,
}

/// Records that a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndRun {
    /// Why it ended.
    pub reason: String,
}

/// Adds stronger evidence to a proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaiseProof {
    /// The evidence.
    pub evidence: Evidence,
    /// Who adds it. The domain refuses the proof's author.
    pub by: Actor,
}
