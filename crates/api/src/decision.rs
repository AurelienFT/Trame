//! Decisions.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// A recorded choice and its reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// The decision's number in its project.
    pub id: u64,
    /// What the decision is about.
    pub title: String,
    /// What was chosen.
    pub choice: String,
    /// Why.
    pub reason: String,
    /// Who recorded it.
    pub author: Actor,
}

impl From<&tramed_core::Decision> for Decision {
    fn from(decision: &tramed_core::Decision) -> Self {
        Self {
            id: decision.id().get(),
            title: decision.title().to_owned(),
            choice: decision.choice().to_owned(),
            reason: decision.reason().to_owned(),
            author: decision.author().into(),
        }
    }
}

impl TryFrom<Decision> for tramed_core::Decision {
    type Error = InvalidData;

    fn try_from(decision: Decision) -> Result<Self, InvalidData> {
        Ok(Self::record(
            tramed_core::DecisionId::new(decision.id),
            decision.title,
            decision.choice,
            decision.reason,
            decision.author.try_into()?,
        )?)
    }
}
