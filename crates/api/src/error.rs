//! How a refusal crosses the network.
//!
//! The server answers a refused request with a [`Refusal`]. A client turns
//! it back into the same [`StoreError`] the local store would have given,
//! so code written against the `Store` trait reacts the same way to both.
//!
//! The domain's errors name fields and kinds of object with `&'static str`.
//! Text received from a server is not static, so this module knows the
//! names the domain uses and maps received text back to them. A name it
//! does not know (a newer server, or not a Tramed server) becomes a backend
//! failure that carries the server's message: nothing is lost, only the
//! type.

use serde::{Deserialize, Serialize};
use tramed_core::{CriterionId, Error, IntentId, RunId, StepId, StoreError};

use crate::Level;

/// A refused request: what was wrong, as data and as a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// What was wrong, for programs.
    pub error: Problem,
    /// The same, in plain words, for people.
    pub message: String,
}

/// What was wrong with a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Problem {
    /// A required text was empty.
    EmptyField {
        /// The field's name.
        field: String,
    },
    /// Not a full commit SHA.
    InvalidCommitSha {
        /// What was given.
        value: String,
    },
    /// Not a path inside the repository.
    InvalidPath {
        /// What was given.
        value: String,
    },
    /// Reserved to a person.
    NotAPerson {
        /// What was attempted.
        action: String,
    },
    /// The intent is already approved.
    AlreadyApproved,
    /// An intent needs a criterion to be approved.
    NoCriteria,
    /// Two criteria share a number.
    DuplicateCriterion {
        /// The number.
        criterion: u64,
    },
    /// Two steps share a number.
    DuplicateStep {
        /// The number.
        step: u64,
    },
    /// A step depends on a step that is not in the plan.
    UnknownDependency {
        /// The step declaring the dependency.
        step: u64,
        /// The missing step.
        dependency: u64,
    },
    /// A step draft depends on a position that is not in the list.
    UnknownStepPosition {
        /// Position of the step declaring the dependency.
        step: usize,
        /// The position that does not exist.
        dependency: usize,
    },
    /// The step belongs to another intent's plan.
    StepOutsideIntent {
        /// The step.
        step: u64,
        /// The intent the run works on.
        intent: u64,
    },
    /// The plan's dependencies form a cycle.
    DependencyCycle {
        /// A step on the cycle.
        step: u64,
    },
    /// The run already ended.
    RunAlreadyEnded {
        /// The run.
        run: u64,
    },
    /// The run has not ended.
    RunNotEnded {
        /// The run.
        run: u64,
    },
    /// The author of a proof tried to raise it.
    SelfRaise,
    /// The new evidence does not reach a higher level.
    LevelNotRaised {
        /// The level the proof has.
        current: Level,
        /// The level the evidence supports.
        supported: Level,
    },
    /// A reproduction must come from someone else.
    IndependentCheckRequired,
    /// "Fix confirmed" only applies to a bug fix.
    FixLevelOnFeature,
    /// Nothing of this kind has this number.
    NotFound {
        /// The kind of object, in plain words.
        what: String,
        /// The number that was looked up.
        id: u64,
    },
    /// The request came without a credential, or with one the server does
    /// not accept: unknown, expired or revoked.
    NotSignedIn,
    /// Reserved to a person signed in themselves; a token is not enough.
    NeedsSession {
        /// What was attempted.
        action: String,
    },
    /// This caller may not do this.
    NotAllowed,
    /// The sign-in code is unknown, already used or too old.
    SignInCodeRefused,
    /// Too many sign-in codes were asked for this address and are still
    /// usable. It is the same answer whether or not the address has an
    /// account.
    TooManySignInCodes,
    /// Too many requests came from the caller's network in a short time.
    /// Answered by the proxy in front of the server, not by the server.
    TooManyRequests,
    /// An organisation keeps at least one owner.
    LastOwner,
    /// The name is already used where it must be the only one: by another
    /// organisation, or by another project of the same organisation.
    NameTaken,
    /// The name cannot be used in an address.
    NameUnusable,
    /// The request could not be read.
    BadRequest,
    /// The server failed. The details stay in its logs.
    Internal,
}

impl From<&StoreError> for Refusal {
    fn from(error: &StoreError) -> Self {
        let problem = match error {
            StoreError::Rule(rule) => rule_problem(rule),
            StoreError::NotFound { what, id } => Problem::NotFound {
                what: (*what).to_owned(),
                id: *id,
            },
            StoreError::SchemaTooNew { .. } | StoreError::Corrupt(_) | StoreError::Backend(_) => {
                Problem::Internal
            }
        };
        // What went wrong inside the server is not the caller's business.
        let message = match problem {
            Problem::Internal => "the server could not handle the request".to_owned(),
            _ => error.to_string(),
        };
        Self {
            error: problem,
            message,
        }
    }
}

impl Refusal {
    /// A refusal that is not a rule of the domain, with its sentence.
    pub fn new(error: Problem, message: impl Into<String>) -> Self {
        Self {
            error,
            message: message.into(),
        }
    }

    /// A request that could not be read, with the reason.
    pub fn bad_request(reason: impl Into<String>) -> Self {
        Self {
            error: Problem::BadRequest,
            message: reason.into(),
        }
    }
}

fn rule_problem(rule: &Error) -> Problem {
    match rule {
        Error::EmptyField(field) => Problem::EmptyField {
            field: (*field).to_owned(),
        },
        Error::InvalidCommitSha(value) => Problem::InvalidCommitSha {
            value: value.clone(),
        },
        Error::InvalidPath(value) => Problem::InvalidPath {
            value: value.clone(),
        },
        Error::NotAPerson { action } => Problem::NotAPerson {
            action: (*action).to_owned(),
        },
        Error::AlreadyApproved => Problem::AlreadyApproved,
        Error::NoCriteria => Problem::NoCriteria,
        Error::DuplicateCriterion(id) => Problem::DuplicateCriterion {
            criterion: id.get(),
        },
        Error::DuplicateStep(id) => Problem::DuplicateStep { step: id.get() },
        Error::UnknownDependency { step, dependency } => Problem::UnknownDependency {
            step: step.get(),
            dependency: dependency.get(),
        },
        Error::UnknownStepPosition { step, dependency } => Problem::UnknownStepPosition {
            step: *step,
            dependency: *dependency,
        },
        Error::StepOutsideIntent { step, intent } => Problem::StepOutsideIntent {
            step: step.get(),
            intent: intent.get(),
        },
        Error::DependencyCycle(id) => Problem::DependencyCycle { step: id.get() },
        Error::RunAlreadyEnded(id) => Problem::RunAlreadyEnded { run: id.get() },
        Error::RunNotEnded(id) => Problem::RunNotEnded { run: id.get() },
        Error::SelfRaise => Problem::SelfRaise,
        Error::LevelNotRaised { current, supported } => Problem::LevelNotRaised {
            current: (*current).into(),
            supported: (*supported).into(),
        },
        Error::IndependentCheckRequired => Problem::IndependentCheckRequired,
        Error::FixLevelOnFeature => Problem::FixLevelOnFeature,
    }
}

/// The fields the domain can report as empty.
const FIELDS: &[&str] = &[
    "actor name",
    "branch",
    "choice",
    "claim",
    "criterion",
    "explanation",
    "failing test",
    "location",
    "reason",
    "report",
    "session",
    "step title",
    "summary",
    "test name",
    "title",
];

/// What the domain reserves to a person.
const ACTIONS: &[&str] = &["approve an intent"];

/// The kinds of object a store can fail to find.
const KINDS: &[&str] = &[
    "criterion",
    "intent",
    "organisation",
    "plan",
    "project",
    "proof",
    "run",
    "step",
];

fn known(names: &'static [&'static str], received: &str) -> Option<&'static str> {
    names.iter().copied().find(|name| *name == received)
}

impl From<Refusal> for StoreError {
    /// The error the local store would have given for the same refusal.
    fn from(refusal: Refusal) -> Self {
        let Refusal { error, message } = refusal;
        let untyped = || StoreError::Backend(format!("the server refused: {message}").into());
        let rule = match error {
            Problem::EmptyField { field } => match known(FIELDS, &field) {
                Some(field) => Error::EmptyField(field),
                None => return untyped(),
            },
            Problem::InvalidCommitSha { value } => Error::InvalidCommitSha(value),
            Problem::InvalidPath { value } => Error::InvalidPath(value),
            Problem::NotAPerson { action } => match known(ACTIONS, &action) {
                Some(action) => Error::NotAPerson { action },
                None => return untyped(),
            },
            Problem::AlreadyApproved => Error::AlreadyApproved,
            Problem::NoCriteria => Error::NoCriteria,
            Problem::DuplicateCriterion { criterion } => {
                Error::DuplicateCriterion(CriterionId::new(criterion))
            }
            Problem::DuplicateStep { step } => Error::DuplicateStep(StepId::new(step)),
            Problem::UnknownDependency { step, dependency } => Error::UnknownDependency {
                step: StepId::new(step),
                dependency: StepId::new(dependency),
            },
            Problem::UnknownStepPosition { step, dependency } => {
                Error::UnknownStepPosition { step, dependency }
            }
            Problem::StepOutsideIntent { step, intent } => Error::StepOutsideIntent {
                step: StepId::new(step),
                intent: IntentId::new(intent),
            },
            Problem::DependencyCycle { step } => Error::DependencyCycle(StepId::new(step)),
            Problem::RunAlreadyEnded { run } => Error::RunAlreadyEnded(RunId::new(run)),
            Problem::RunNotEnded { run } => Error::RunNotEnded(RunId::new(run)),
            Problem::SelfRaise => Error::SelfRaise,
            Problem::LevelNotRaised { current, supported } => Error::LevelNotRaised {
                current: current.into(),
                supported: supported.into(),
            },
            Problem::IndependentCheckRequired => Error::IndependentCheckRequired,
            Problem::FixLevelOnFeature => Error::FixLevelOnFeature,
            Problem::NotFound { what, id } => {
                return match known(KINDS, &what) {
                    Some(what) => StoreError::NotFound { what, id },
                    None => untyped(),
                };
            }
            Problem::NotSignedIn
            | Problem::NeedsSession { .. }
            | Problem::NotAllowed
            | Problem::SignInCodeRefused
            | Problem::TooManySignInCodes
            | Problem::TooManyRequests
            | Problem::LastOwner
            | Problem::NameTaken
            | Problem::NameUnusable
            | Problem::BadRequest
            | Problem::Internal => return untyped(),
        };
        StoreError::Rule(rule)
    }
}
