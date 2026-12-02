//! Who did something.

use serde::{Deserialize, Serialize};

use crate::InvalidData;

/// The kind of actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    /// A human.
    Person,
    /// An AI agent.
    Agent,
    /// An external tool or integration.
    Integration,
}

/// Someone or something that acts on the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    /// The kind of actor.
    pub kind: ActorKind,
    /// The actor's name.
    pub name: String,
}

impl From<tramed_core::ActorKind> for ActorKind {
    fn from(kind: tramed_core::ActorKind) -> Self {
        match kind {
            tramed_core::ActorKind::Person => Self::Person,
            tramed_core::ActorKind::Agent => Self::Agent,
            tramed_core::ActorKind::Integration => Self::Integration,
        }
    }
}

impl From<ActorKind> for tramed_core::ActorKind {
    fn from(kind: ActorKind) -> Self {
        match kind {
            ActorKind::Person => Self::Person,
            ActorKind::Agent => Self::Agent,
            ActorKind::Integration => Self::Integration,
        }
    }
}

impl From<&tramed_core::Actor> for Actor {
    fn from(actor: &tramed_core::Actor) -> Self {
        Self {
            kind: actor.kind().into(),
            name: actor.name().to_owned(),
        }
    }
}

impl TryFrom<Actor> for tramed_core::Actor {
    type Error = InvalidData;

    fn try_from(actor: Actor) -> Result<Self, InvalidData> {
        Ok(Self::new(actor.kind.into(), actor.name)?)
    }
}
