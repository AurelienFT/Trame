//! Typed errors for every rule the core enforces.

use std::fmt;

use crate::{CriterionId, IntentId, Level, RunId, StepId};

/// A rule of the domain was broken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required text field was empty or only whitespace.
    EmptyField(&'static str),
    /// A commit identifier is not a full 40- or 64-character hex SHA.
    InvalidCommitSha(String),
    /// A path is empty, absolute, or leaves the repository.
    InvalidPath(String),
    /// The action is reserved to a person, and the actor is not one.
    NotAPerson {
        /// What was attempted.
        action: &'static str,
    },
    /// The intent is already approved and nothing changed since.
    AlreadyApproved,
    /// An intent cannot be approved without at least one criterion.
    NoCriteria,
    /// Two criteria share an identifier.
    DuplicateCriterion(CriterionId),
    /// Two steps of a plan share an identifier.
    DuplicateStep(StepId),
    /// A step depends on a step that is not in the plan.
    UnknownDependency {
        /// The step declaring the dependency.
        step: StepId,
        /// The missing dependency.
        dependency: StepId,
    },
    /// A step draft depends on a position that is not in the list.
    UnknownStepPosition {
        /// Position of the step declaring the dependency.
        step: usize,
        /// The position that does not exist.
        dependency: usize,
    },
    /// A run was given a step that belongs to another intent's plan.
    StepOutsideIntent {
        /// The step.
        step: StepId,
        /// The intent the run works on.
        intent: IntentId,
    },
    /// The plan's dependencies form a cycle through this step.
    DependencyCycle(StepId),
    /// The run already ended.
    RunAlreadyEnded(RunId),
    /// The run is still going, so it cannot be picked up again.
    RunNotEnded(RunId),
    /// The author of a proof tried to raise its level.
    SelfRaise,
    /// A raise must reach a strictly higher level than the current one.
    LevelNotRaised {
        /// Level the proof already has.
        current: Level,
        /// Level the new evidence supports.
        supported: Level,
    },
    /// Reproduction must come from someone other than the proof's author.
    IndependentCheckRequired,
    /// "Fix confirmed" only applies to an intent that fixes a bug.
    FixLevelOnFeature,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => write!(f, "`{field}` must not be empty"),
            Self::InvalidCommitSha(sha) => {
                write!(
                    f,
                    "`{sha}` is not a full commit SHA (40 or 64 hex characters)"
                )
            }
            Self::InvalidPath(path) => write!(
                f,
                "`{path}` is not a path inside the repository (relative, `/`-separated, no `..`)"
            ),
            Self::NotAPerson { action } => write!(f, "only a person can {action}"),
            Self::AlreadyApproved => write!(f, "the intent is already approved"),
            Self::NoCriteria => write!(f, "an intent needs at least one criterion to be approved"),
            Self::DuplicateCriterion(id) => write!(f, "criterion {} already exists", id.get()),
            Self::DuplicateStep(id) => write!(f, "step {} appears twice in the plan", id.get()),
            Self::UnknownDependency { step, dependency } => write!(
                f,
                "step {} depends on step {}, which is not in the plan",
                step.get(),
                dependency.get()
            ),
            Self::UnknownStepPosition { step, dependency } => write!(
                f,
                "step at position {step} depends on position {dependency}, which is not in the plan"
            ),
            Self::StepOutsideIntent { step, intent } => write!(
                f,
                "step {} does not belong to a plan of intent {}",
                step.get(),
                intent.get()
            ),
            Self::DependencyCycle(id) => {
                write!(
                    f,
                    "the plan's dependencies form a cycle through step {}",
                    id.get()
                )
            }
            Self::RunAlreadyEnded(id) => write!(f, "run {} already ended", id.get()),
            Self::RunNotEnded(id) => write!(f, "run {} has not ended", id.get()),
            Self::SelfRaise => write!(f, "the author of a proof cannot raise its level"),
            Self::LevelNotRaised { current, supported } => write!(
                f,
                "the new evidence supports \"{}\", which is not above \"{}\"",
                supported.label(),
                current.label()
            ),
            Self::IndependentCheckRequired => {
                write!(
                    f,
                    "a reproduction must be done by someone other than the author"
                )
            }
            Self::FixLevelOnFeature => {
                write!(f, "\"{}\" only applies to a bug fix", Level::T4.label())
            }
        }
    }
}

impl std::error::Error for Error {}
