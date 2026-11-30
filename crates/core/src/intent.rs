//! Intents: a feature or fix, its reason, and its checkable criteria.
//! The intent is the root of a small graph whose children are its criteria.
//! It is the only object that needs a person's approval.

use crate::{Actor, CriterionId, Error, IntentId, non_empty};

/// Whether the intent adds something, fixes a bug, or is upkeep. Only a fix
/// can reach [`crate::Level::T4`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntentKind {
    /// A new capability or change.
    Feature,
    /// A bug fix.
    Fix,
    /// Upkeep with no change in behaviour: a rename, a dependency update, a
    /// move to new templates.
    Chore,
}

/// A checkable statement the intent must satisfy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criterion {
    id: CriterionId,
    statement: String,
    proposed_by: Actor,
}

impl Criterion {
    /// The criterion's identifier.
    pub fn id(&self) -> CriterionId {
        self.id
    }

    /// The checkable statement.
    pub fn statement(&self) -> &str {
        &self.statement
    }

    /// Who proposed it.
    pub fn proposed_by(&self) -> &Actor {
        &self.proposed_by
    }
}

/// Where the intent stands with respect to a person's approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approval {
    /// Proposed, waiting for a person.
    Pending,
    /// Approved by this person, criteria included.
    Approved {
        /// The person who approved.
        by: Actor,
    },
}

/// A feature or fix, with its reason and criteria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    id: IntentId,
    kind: IntentKind,
    title: String,
    reason: String,
    proposed_by: Actor,
    criteria: Vec<Criterion>,
    approval: Approval,
}

impl Intent {
    /// Proposes an intent. Anyone can propose; it starts pending.
    pub fn propose(
        id: IntentId,
        kind: IntentKind,
        title: impl Into<String>,
        reason: impl Into<String>,
        proposed_by: Actor,
    ) -> Result<Self, Error> {
        Ok(Self {
            id,
            kind,
            title: non_empty("title", title)?,
            reason: non_empty("reason", reason)?,
            proposed_by,
            criteria: Vec::new(),
            approval: Approval::Pending,
        })
    }

    /// Adds a criterion. Anyone can propose one. Adding a criterion to an
    /// approved intent sends it back to pending: the approval covered the
    /// criteria that existed at the time, not this one.
    pub fn propose_criterion(
        &mut self,
        id: CriterionId,
        statement: impl Into<String>,
        proposed_by: Actor,
    ) -> Result<(), Error> {
        if self.criteria.iter().any(|c| c.id == id) {
            return Err(Error::DuplicateCriterion(id));
        }
        let statement = non_empty("criterion", statement)?;
        self.criteria.push(Criterion {
            id,
            statement,
            proposed_by,
        });
        self.approval = Approval::Pending;
        Ok(())
    }

    /// Approves the intent and its current criteria. Only a person can.
    pub fn approve(&mut self, by: &Actor) -> Result<(), Error> {
        if !by.is_person() {
            return Err(Error::NotAPerson {
                action: "approve an intent",
            });
        }
        if self.is_approved() {
            return Err(Error::AlreadyApproved);
        }
        if self.criteria.is_empty() {
            return Err(Error::NoCriteria);
        }
        self.approval = Approval::Approved { by: by.clone() };
        Ok(())
    }

    /// The intent's identifier.
    pub fn id(&self) -> IntentId {
        self.id
    }

    /// Feature or fix.
    pub fn kind(&self) -> IntentKind {
        self.kind
    }

    /// Short title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Why this intent exists.
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Who proposed it.
    pub fn proposed_by(&self) -> &Actor {
        &self.proposed_by
    }

    /// Its criteria, in the order they were proposed.
    pub fn criteria(&self) -> &[Criterion] {
        &self.criteria
    }

    /// Its approval state.
    pub fn approval(&self) -> &Approval {
        &self.approval
    }

    /// Whether a person approved it as it stands.
    pub fn is_approved(&self) -> bool {
        matches!(self.approval, Approval::Approved { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(by: Actor) -> Result<Intent, Error> {
        Intent::propose(
            IntentId::new(1),
            IntentKind::Feature,
            "List intents",
            "People need to see what is planned",
            by,
        )
    }

    #[test]
    fn anyone_can_propose_and_it_starts_pending() -> Result<(), Error> {
        for author in [Actor::person("Ada")?, Actor::agent("claude")?] {
            let i = intent(author)?;
            assert_eq!(i.approval(), &Approval::Pending);
            assert!(i.criteria().is_empty());
        }
        Ok(())
    }

    #[test]
    fn title_and_reason_are_required() -> Result<(), Error> {
        let by = Actor::person("Ada")?;
        let no_title = Intent::propose(IntentId::new(1), IntentKind::Fix, " ", "r", by.clone());
        assert_eq!(no_title, Err(Error::EmptyField("title")));
        let no_reason = Intent::propose(IntentId::new(1), IntentKind::Fix, "t", "", by);
        assert_eq!(no_reason, Err(Error::EmptyField("reason")));
        Ok(())
    }

    #[test]
    fn agent_can_propose_criteria() -> Result<(), Error> {
        let mut i = intent(Actor::person("Ada")?)?;
        i.propose_criterion(
            CriterionId::new(1),
            "Lists all intents",
            Actor::agent("claude")?,
        )?;
        assert_eq!(i.criteria().len(), 1);
        assert_eq!(i.criteria()[0].statement(), "Lists all intents");
        Ok(())
    }

    #[test]
    fn duplicate_or_empty_criterion_is_refused() -> Result<(), Error> {
        let by = Actor::agent("claude")?;
        let mut i = intent(by.clone())?;
        i.propose_criterion(CriterionId::new(1), "a", by.clone())?;
        assert_eq!(
            i.propose_criterion(CriterionId::new(1), "b", by.clone()),
            Err(Error::DuplicateCriterion(CriterionId::new(1)))
        );
        assert_eq!(
            i.propose_criterion(CriterionId::new(2), "  ", by),
            Err(Error::EmptyField("criterion"))
        );
        assert_eq!(i.criteria().len(), 1);
        Ok(())
    }

    #[test]
    fn only_a_person_can_approve() -> Result<(), Error> {
        let mut i = intent(Actor::agent("claude")?)?;
        i.propose_criterion(CriterionId::new(1), "a", Actor::agent("claude")?)?;
        for not_person in [Actor::agent("claude")?, Actor::integration("ci")?] {
            assert_eq!(
                i.approve(&not_person),
                Err(Error::NotAPerson {
                    action: "approve an intent"
                })
            );
        }
        let ada = Actor::person("Ada")?;
        i.approve(&ada)?;
        assert_eq!(i.approval(), &Approval::Approved { by: ada });
        Ok(())
    }

    #[test]
    fn cannot_approve_without_criteria_or_twice() -> Result<(), Error> {
        let ada = Actor::person("Ada")?;
        let mut i = intent(ada.clone())?;
        assert_eq!(i.approve(&ada), Err(Error::NoCriteria));
        i.propose_criterion(CriterionId::new(1), "a", ada.clone())?;
        i.approve(&ada)?;
        assert_eq!(i.approve(&ada), Err(Error::AlreadyApproved));
        Ok(())
    }

    #[test]
    fn new_criterion_after_approval_sends_intent_back_to_pending() -> Result<(), Error> {
        let ada = Actor::person("Ada")?;
        let mut i = intent(ada.clone())?;
        i.propose_criterion(CriterionId::new(1), "a", ada.clone())?;
        i.approve(&ada)?;
        i.propose_criterion(CriterionId::new(2), "b", Actor::agent("claude")?)?;
        assert!(!i.is_approved());
        i.approve(&ada)?;
        assert!(i.is_approved());
        Ok(())
    }
}
