//! Plans and their steps.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// One step of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The step's number in its project.
    pub id: u64,
    /// Short title.
    pub title: String,
    /// The steps that must be done first.
    #[serde(default)]
    pub depends_on: Vec<u64>,
}

/// Steps with dependencies, written for one intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The plan's number in its project.
    pub id: u64,
    /// The intent it is for.
    pub intent: u64,
    /// Who wrote it.
    pub author: Actor,
    /// Its steps, each after the steps it depends on.
    pub steps: Vec<Step>,
}

/// A step to put in a new plan. It has no number yet, so dependencies are
/// positions in the list of drafts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepDraft {
    /// Short title.
    pub title: String,
    /// Positions, in the same list, of the steps that must be done first.
    #[serde(default)]
    pub depends_on: Vec<usize>,
}

impl From<&tramed_core::Plan> for Plan {
    fn from(plan: &tramed_core::Plan) -> Self {
        Self {
            id: plan.id().get(),
            intent: plan.intent().get(),
            author: plan.author().into(),
            steps: plan
                .steps()
                .iter()
                .map(|step| Step {
                    id: step.id().get(),
                    title: step.title().to_owned(),
                    depends_on: step.depends_on().iter().map(|id| id.get()).collect(),
                })
                .collect(),
        }
    }
}

impl TryFrom<Plan> for tramed_core::Plan {
    type Error = InvalidData;

    /// A plan with a repeated step, a dependency on a step it does not have,
    /// or a cycle is refused.
    fn try_from(plan: Plan) -> Result<Self, InvalidData> {
        let mut steps = Vec::with_capacity(plan.steps.len());
        for step in plan.steps {
            steps.push(tramed_core::Step::new(
                tramed_core::StepId::new(step.id),
                step.title,
                step.depends_on.into_iter().map(tramed_core::StepId::new),
            )?);
        }
        Ok(Self::new(
            tramed_core::PlanId::new(plan.id),
            tramed_core::IntentId::new(plan.intent),
            plan.author.try_into()?,
            steps,
        )?)
    }
}

impl From<&tramed_core::StepDraft> for StepDraft {
    fn from(draft: &tramed_core::StepDraft) -> Self {
        Self {
            title: draft.title.clone(),
            depends_on: draft.depends_on.clone(),
        }
    }
}

impl From<StepDraft> for tramed_core::StepDraft {
    /// A draft is checked when the plan is written, not before.
    fn from(draft: StepDraft) -> Self {
        Self {
            title: draft.title,
            depends_on: draft.depends_on,
        }
    }
}
