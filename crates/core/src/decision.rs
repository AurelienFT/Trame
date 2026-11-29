//! Decisions: a recorded choice and its reason.

use crate::{Actor, DecisionId, Error, non_empty};

/// A choice worth remembering. People and agents can record one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    id: DecisionId,
    title: String,
    choice: String,
    reason: String,
    author: Actor,
}

impl Decision {
    /// Records a decision.
    pub fn record(
        id: DecisionId,
        title: impl Into<String>,
        choice: impl Into<String>,
        reason: impl Into<String>,
        author: Actor,
    ) -> Result<Self, Error> {
        Ok(Self {
            id,
            title: non_empty("title", title)?,
            choice: non_empty("choice", choice)?,
            reason: non_empty("reason", reason)?,
            author,
        })
    }

    /// The decision's identifier.
    pub fn id(&self) -> DecisionId {
        self.id
    }

    /// Short title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// What was chosen.
    pub fn choice(&self) -> &str {
        &self.choice
    }

    /// Why.
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Who decided.
    pub fn author(&self) -> &Actor {
        &self.author
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_can_record_a_decision() -> Result<(), Error> {
        let d = Decision::record(
            DecisionId::new(1),
            "Storage",
            "SQLite",
            "Concurrent writers",
            Actor::agent("claude")?,
        )?;
        assert_eq!(d.choice(), "SQLite");
        Ok(())
    }

    #[test]
    fn every_field_is_required() -> Result<(), Error> {
        let by = Actor::person("Ada")?;
        let id = DecisionId::new(1);
        assert_eq!(
            Decision::record(id, "", "c", "r", by.clone()),
            Err(Error::EmptyField("title"))
        );
        assert_eq!(
            Decision::record(id, "t", "", "r", by.clone()),
            Err(Error::EmptyField("choice"))
        );
        assert_eq!(
            Decision::record(id, "t", "c", " ", by),
            Err(Error::EmptyField("reason"))
        );
        Ok(())
    }
}
