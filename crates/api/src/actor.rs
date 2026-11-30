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

impl From<trame_core::ActorKind> for ActorKind {
    fn from(kind: trame_core::ActorKind) -> Self {
        match kind {
            trame_core::ActorKind::Person => Self::Person,
            trame_core::ActorKind::Agent => Self::Agent,
            trame_core::ActorKind::Integration => Self::Integration,
        }
    }
}

impl From<ActorKind> for trame_core::ActorKind {
    fn from(kind: ActorKind) -> Self {
        match kind {
            ActorKind::Person => Self::Person,
            ActorKind::Agent => Self::Agent,
            ActorKind::Integration => Self::Integration,
        }
    }
}

impl From<&trame_core::Actor> for Actor {
    fn from(actor: &trame_core::Actor) -> Self {
        Self {
            kind: actor.kind().into(),
            name: actor.name().to_owned(),
        }
    }
}

impl TryFrom<Actor> for trame_core::Actor {
    type Error = InvalidData;

    fn try_from(actor: Actor) -> Result<Self, InvalidData> {
        Ok(Self::new(actor.kind.into(), actor.name)?)
    }
}
