//! Who did something. A person and an agent follow the same contract; only
//! approving an intent is reserved to a person.

use crate::{Error, non_empty};

/// The kind of actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActorKind {
    /// A human.
    Person,
    /// An AI agent.
    Agent,
    /// An external tool or integration (CI, error tracker...).
    Integration,
}

/// Someone or something that acts on the project.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Actor {
    kind: ActorKind,
    name: String,
}

impl Actor {
    /// Builds an actor of the given kind.
    pub fn new(kind: ActorKind, name: impl Into<String>) -> Result<Self, Error> {
        Ok(Self {
            kind,
            name: non_empty("actor name", name)?,
        })
    }

    /// A human.
    pub fn person(name: impl Into<String>) -> Result<Self, Error> {
        Self::new(ActorKind::Person, name)
    }

    /// An AI agent.
    pub fn agent(name: impl Into<String>) -> Result<Self, Error> {
        Self::new(ActorKind::Agent, name)
    }

    /// An external tool or integration.
    pub fn integration(name: impl Into<String>) -> Result<Self, Error> {
        Self::new(ActorKind::Integration, name)
    }

    /// The kind of actor.
    pub fn kind(&self) -> ActorKind {
        self.kind
    }

    /// The actor's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the actor is a person.
    pub fn is_person(&self) -> bool {
        self.kind == ActorKind::Person
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_name_is_trimmed_and_required() -> Result<(), Error> {
        assert_eq!(Actor::person("  Ada ")?.name(), "Ada");
        assert_eq!(Actor::agent(" "), Err(Error::EmptyField("actor name")));
        Ok(())
    }

    #[test]
    fn only_person_kind_is_a_person() -> Result<(), Error> {
        assert!(Actor::person("Ada")?.is_person());
        assert!(!Actor::agent("claude")?.is_person());
        assert!(!Actor::integration("ci")?.is_person());
        Ok(())
    }

    #[test]
    fn same_name_different_kind_is_a_different_actor() -> Result<(), Error> {
        assert_ne!(Actor::person("x")?, Actor::agent("x")?);
        Ok(())
    }
}
