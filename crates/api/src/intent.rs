//! Intents and their criteria.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// What an intent is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentKind {
    /// New behaviour.
    Feature,
    /// A bug fix.
    Fix,
    /// Upkeep with no change in behaviour.
    Chore,
}

/// A checkable statement an intent must satisfy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    /// The criterion's number in its project.
    pub id: u64,
    /// The statement.
    pub statement: String,
    /// Who proposed it.
    pub proposed_by: Actor,
}

/// A feature or fix, with its reason and its criteria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intent {
    /// The intent's number in its project.
    pub id: u64,
    /// What it is for.
    pub kind: IntentKind,
    /// Short title.
    pub title: String,
    /// Why it is worth doing.
    pub reason: String,
    /// Who proposed it.
    pub proposed_by: Actor,
    /// Its criteria, oldest first.
    #[serde(default)]
    pub criteria: Vec<Criterion>,
    /// The person who approved it as it stands. Absent while it waits for
    /// approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<Actor>,
}

impl From<tramed_core::IntentKind> for IntentKind {
    fn from(kind: tramed_core::IntentKind) -> Self {
        match kind {
            tramed_core::IntentKind::Feature => Self::Feature,
            tramed_core::IntentKind::Fix => Self::Fix,
            tramed_core::IntentKind::Chore => Self::Chore,
        }
    }
}

impl From<IntentKind> for tramed_core::IntentKind {
    fn from(kind: IntentKind) -> Self {
        match kind {
            IntentKind::Feature => Self::Feature,
            IntentKind::Fix => Self::Fix,
            IntentKind::Chore => Self::Chore,
        }
    }
}

impl From<&tramed_core::Intent> for Intent {
    fn from(intent: &tramed_core::Intent) -> Self {
        Self {
            id: intent.id().get(),
            kind: intent.kind().into(),
            title: intent.title().to_owned(),
            reason: intent.reason().to_owned(),
            proposed_by: intent.proposed_by().into(),
            criteria: intent
                .criteria()
                .iter()
                .map(|criterion| Criterion {
                    id: criterion.id().get(),
                    statement: criterion.statement().to_owned(),
                    proposed_by: criterion.proposed_by().into(),
                })
                .collect(),
            approved_by: match intent.approval() {
                tramed_core::Approval::Pending => None,
                tramed_core::Approval::Approved { by } => Some(by.into()),
            },
        }
    }
}

impl TryFrom<Intent> for tramed_core::Intent {
    type Error = InvalidData;

    /// Replays the intent: proposed, then each criterion, then the approval.
    /// An approval by anyone but a person, or of an intent without
    /// criteria, is refused here as it would be on the server.
    fn try_from(intent: Intent) -> Result<Self, InvalidData> {
        let mut rebuilt = Self::propose(
            tramed_core::IntentId::new(intent.id),
            intent.kind.into(),
            intent.title,
            intent.reason,
            intent.proposed_by.try_into()?,
        )?;
        for criterion in intent.criteria {
            rebuilt.propose_criterion(
                tramed_core::CriterionId::new(criterion.id),
                criterion.statement,
                criterion.proposed_by.try_into()?,
            )?;
        }
        if let Some(by) = intent.approved_by {
            rebuilt.approve(&by.try_into()?)?;
        }
        Ok(rebuilt)
    }
}
