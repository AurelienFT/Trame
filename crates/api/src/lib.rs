//! What crosses the network between Tramed's server and its clients
//! (decision 0006).
//!
//! The types here are plain data: every field is public and they can be
//! encoded and decoded. They enforce nothing. The rules live in
//! `tramed-core`, whose types cannot be built without passing through them.
//!
//! So each wire type converts both ways:
//!
//! - from a domain object, which cannot fail;
//! - to a domain object, which replays the data through the domain's own
//!   constructors and refuses whatever they refuse. A client therefore never
//!   holds a domain object the rules would not have allowed, whatever a
//!   server (or something pretending to be one) sent.
//!
//! Identifiers travel as plain numbers. Verdicts and levels travel as their
//! internal codes; the wire is not user-facing text.

pub mod account;
mod actor;
pub mod address;
pub mod archive;
pub mod ci;
mod decision;
mod error;
mod intent;
pub mod organisation;
mod plan;
mod proof;
pub mod request;
mod run;
mod signal;
pub mod snapshot;

use std::fmt;

pub use actor::{Actor, ActorKind};
pub use decision::Decision;
pub use error::{Problem, Refusal};
pub use intent::{Criterion, Intent, IntentKind};
pub use plan::{Plan, Step, StepDraft};
pub use proof::{Evidence, Level, Proof, ProofProposal, Verdict};
pub use run::Run;
pub use signal::Signal;

/// Why received data could not become a domain object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidData {
    /// A rule of the domain refused it.
    Rule(tramed_core::Error),
    /// The parts of the object contradict each other.
    Inconsistent(&'static str),
}

impl fmt::Display for InvalidData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule(error) => write!(f, "the data breaks a rule: {error}"),
            Self::Inconsistent(what) => write!(f, "the data contradicts itself: {what}"),
        }
    }
}

impl std::error::Error for InvalidData {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rule(error) => Some(error),
            Self::Inconsistent(_) => None,
        }
    }
}

impl From<tramed_core::Error> for InvalidData {
    fn from(error: tramed_core::Error) -> Self {
        Self::Rule(error)
    }
}
