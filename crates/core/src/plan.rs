//! Plans: steps with dependencies. Created by a person or a planning agent.

use std::collections::{HashMap, HashSet};

use crate::{Actor, Error, IntentId, PlanId, StepId, non_empty};

/// One step of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    id: StepId,
    title: String,
    depends_on: Vec<StepId>,
}

impl Step {
    /// Builds a step that depends on the given steps.
    pub fn new(
        id: StepId,
        title: impl Into<String>,
        depends_on: impl IntoIterator<Item = StepId>,
    ) -> Result<Self, Error> {
        Ok(Self {
            id,
            title: non_empty("step title", title)?,
            depends_on: depends_on.into_iter().collect(),
        })
    }

    /// The step's identifier.
    pub fn id(&self) -> StepId {
        self.id
    }

    /// Short title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Steps that must be done first.
    pub fn depends_on(&self) -> &[StepId] {
        &self.depends_on
    }
}

/// Steps for one intent, with dependencies that are known and acyclic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    id: PlanId,
    intent: IntentId,
    author: Actor,
    steps: Vec<Step>,
}

impl Plan {
    /// Builds a plan. Refuses duplicate steps, unknown dependencies and
    /// cycles. Steps are kept in an order where each one comes after its
    /// dependencies; ties keep the order given.
    pub fn new(
        id: PlanId,
        intent: IntentId,
        author: Actor,
        steps: Vec<Step>,
    ) -> Result<Self, Error> {
        let mut seen = HashSet::new();
        for step in &steps {
            if !seen.insert(step.id) {
                return Err(Error::DuplicateStep(step.id));
            }
        }
        for step in &steps {
            if let Some(&dependency) = step.depends_on.iter().find(|d| !seen.contains(d)) {
                return Err(Error::UnknownDependency {
                    step: step.id,
                    dependency,
                });
            }
        }
        let steps = topological_order(steps)?;
        Ok(Self {
            id,
            intent,
            author,
            steps,
        })
    }

    /// The plan's identifier.
    pub fn id(&self) -> PlanId {
        self.id
    }

    /// The intent this plan serves.
    pub fn intent(&self) -> IntentId {
        self.intent
    }

    /// Who wrote the plan.
    pub fn author(&self) -> &Actor {
        &self.author
    }

    /// Steps, each after its dependencies.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

/// Kahn's algorithm, stable with respect to the input order. All
/// dependencies are known to exist.
fn topological_order(steps: Vec<Step>) -> Result<Vec<Step>, Error> {
    let mut remaining: HashMap<StepId, usize> =
        steps.iter().map(|s| (s.id, s.depends_on.len())).collect();
    let mut ordered = Vec::with_capacity(steps.len());
    let mut pending = steps;
    while let Some(first) = pending.first().map(Step::id) {
        let (ready, blocked): (Vec<Step>, Vec<Step>) = pending
            .into_iter()
            .partition(|s| remaining.get(&s.id) == Some(&0));
        if ready.is_empty() {
            return Err(Error::DependencyCycle(first));
        }
        for done in &ready {
            for step in &blocked {
                let count = step.depends_on.iter().filter(|d| **d == done.id).count();
                if let Some(n) = remaining.get_mut(&step.id) {
                    *n -= count;
                }
            }
        }
        ordered.extend(ready);
        pending = blocked;
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: u64, deps: &[u64]) -> Result<Step, Error> {
        Step::new(
            StepId::new(id),
            format!("step {id}"),
            deps.iter().map(|d| StepId::new(*d)),
        )
    }

    fn plan(steps: Vec<Step>) -> Result<Plan, Error> {
        Plan::new(
            PlanId::new(1),
            IntentId::new(1),
            Actor::agent("planner")?,
            steps,
        )
    }

    fn order(p: &Plan) -> Vec<u64> {
        p.steps().iter().map(|s| s.id().get()).collect()
    }

    #[test]
    fn steps_come_after_their_dependencies() -> Result<(), Error> {
        let p = plan(vec![s(3, &[1, 2])?, s(1, &[])?, s(2, &[1])?])?;
        assert_eq!(order(&p), [1, 2, 3]);
        Ok(())
    }

    #[test]
    fn independent_steps_keep_the_given_order() -> Result<(), Error> {
        let p = plan(vec![s(2, &[])?, s(1, &[])?, s(3, &[])?])?;
        assert_eq!(order(&p), [2, 1, 3]);
        Ok(())
    }

    #[test]
    fn empty_plan_is_allowed() -> Result<(), Error> {
        assert!(plan(vec![])?.steps().is_empty());
        Ok(())
    }

    #[test]
    fn duplicate_step_is_refused() -> Result<(), Error> {
        assert_eq!(
            plan(vec![s(1, &[])?, s(1, &[])?]),
            Err(Error::DuplicateStep(StepId::new(1)))
        );
        Ok(())
    }

    #[test]
    fn unknown_dependency_is_refused() -> Result<(), Error> {
        assert_eq!(
            plan(vec![s(1, &[9])?]),
            Err(Error::UnknownDependency {
                step: StepId::new(1),
                dependency: StepId::new(9)
            })
        );
        Ok(())
    }

    #[test]
    fn cycles_are_refused() -> Result<(), Error> {
        assert!(matches!(
            plan(vec![s(1, &[1])?]),
            Err(Error::DependencyCycle(_))
        ));
        assert!(matches!(
            plan(vec![s(1, &[])?, s(2, &[3])?, s(3, &[2])?]),
            Err(Error::DependencyCycle(_))
        ));
        Ok(())
    }

    #[test]
    fn step_title_is_required() {
        assert_eq!(
            Step::new(StepId::new(1), "", []),
            Err(Error::EmptyField("step title"))
        );
    }
}
