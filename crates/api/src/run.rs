//! Runs.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// One attempt at some work, by an agent or by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The run's number in its project.
    pub id: u64,
    /// Who does the work.
    pub author: Actor,
    /// The intent it works on, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<u64>,
    /// The plan step it attempts, if any. Only with an intent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u64>,
    /// The git branch, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The agent session, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Why it ended. Absent while it is going.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
}

impl From<&tramed_core::Run> for Run {
    fn from(run: &tramed_core::Run) -> Self {
        Self {
            id: run.id().get(),
            author: run.author().into(),
            intent: run.intent().map(tramed_core::IntentId::get),
            step: run.step().map(tramed_core::StepId::get),
            branch: run.branch().map(str::to_owned),
            session: run.session().map(str::to_owned),
            ended: run.ended().map(str::to_owned),
        }
    }
}

impl TryFrom<Run> for tramed_core::Run {
    type Error = InvalidData;

    fn try_from(run: Run) -> Result<Self, InvalidData> {
        let mut rebuilt = Self::start(tramed_core::RunId::new(run.id), run.author.try_into()?);
        match (run.intent, run.step) {
            (Some(intent), step) => {
                rebuilt = rebuilt.for_work(
                    tramed_core::IntentId::new(intent),
                    step.map(tramed_core::StepId::new),
                );
            }
            (None, Some(_)) => {
                return Err(InvalidData::Inconsistent("a run has a step but no intent"));
            }
            (None, None) => {}
        }
        if let Some(branch) = run.branch {
            rebuilt = rebuilt.on_branch(branch)?;
        }
        if let Some(session) = run.session {
            rebuilt = rebuilt.in_session(session)?;
        }
        if let Some(reason) = run.ended {
            rebuilt = rebuilt.end(reason)?;
        }
        Ok(rebuilt)
    }
}
