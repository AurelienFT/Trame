//! Runs: one attempt at a step, by an agent or a person.

use crate::{Actor, Error, IntentId, RunId, StepId, non_empty};

/// One attempt. A run recorded by a hook may not know its intent or step
/// yet; they can be attached later. A run by hand follows the same contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    id: RunId,
    author: Actor,
    intent: Option<IntentId>,
    step: Option<StepId>,
    branch: Option<String>,
    session: Option<String>,
    ended: Option<String>,
}

impl Run {
    /// Starts a run.
    pub fn start(id: RunId, author: Actor) -> Self {
        Self {
            id,
            author,
            intent: None,
            step: None,
            branch: None,
            session: None,
            ended: None,
        }
    }

    /// Ties the run to an intent and, optionally, one of its plan's steps.
    pub fn for_work(mut self, intent: IntentId, step: Option<StepId>) -> Self {
        self.intent = Some(intent);
        self.step = step;
        self
    }

    /// Records the git branch the run works on.
    pub fn on_branch(mut self, branch: impl Into<String>) -> Result<Self, Error> {
        self.branch = Some(non_empty("branch", branch)?);
        Ok(self)
    }

    /// Records the agent session identifier, if any.
    pub fn in_session(mut self, session: impl Into<String>) -> Result<Self, Error> {
        self.session = Some(non_empty("session", session)?);
        Ok(self)
    }

    /// Ends the run, with the reason in a few words (for example how the
    /// session closed). A run that already ended cannot end again.
    pub fn end(mut self, reason: impl Into<String>) -> Result<Self, Error> {
        if self.ended.is_some() {
            return Err(Error::RunAlreadyEnded(self.id));
        }
        self.ended = Some(non_empty("reason", reason)?);
        Ok(self)
    }

    /// Picks an ended run up again, as when a session is resumed.
    pub fn resume(mut self) -> Result<Self, Error> {
        if self.ended.is_none() {
            return Err(Error::RunNotEnded(self.id));
        }
        self.ended = None;
        Ok(self)
    }

    /// Why the run ended, or `None` while it is still going.
    pub fn ended(&self) -> Option<&str> {
        self.ended.as_deref()
    }

    /// The run's identifier.
    pub fn id(&self) -> RunId {
        self.id
    }

    /// Who runs it.
    pub fn author(&self) -> &Actor {
        &self.author
    }

    /// The intent it serves, if known.
    pub fn intent(&self) -> Option<IntentId> {
        self.intent
    }

    /// The step it attempts, if known.
    pub fn step(&self) -> Option<StepId> {
        self.step
    }

    /// The branch, if known.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// The session identifier, if any.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_starts_without_intent_and_can_be_tied_later() -> Result<(), Error> {
        let run = Run::start(RunId::new(1), Actor::agent("claude")?);
        assert_eq!(run.intent(), None);
        let run = run
            .for_work(IntentId::new(3), Some(StepId::new(2)))
            .on_branch("feat/x")?
            .in_session("abc")?;
        assert_eq!(run.intent(), Some(IntentId::new(3)));
        assert_eq!(run.step(), Some(StepId::new(2)));
        assert_eq!(run.branch(), Some("feat/x"));
        assert_eq!(run.session(), Some("abc"));
        Ok(())
    }

    #[test]
    fn a_person_can_run_by_hand_without_a_session() -> Result<(), Error> {
        let run = Run::start(RunId::new(1), Actor::person("Ada")?).on_branch("fix/y")?;
        assert!(run.author().is_person());
        assert_eq!(run.session(), None);
        Ok(())
    }

    #[test]
    fn a_run_ends_once_and_can_be_picked_up_again() -> Result<(), Error> {
        let run = Run::start(RunId::new(1), Actor::agent("claude")?);
        assert_eq!(run.ended(), None);
        assert_eq!(run.clone().resume(), Err(Error::RunNotEnded(RunId::new(1))));
        assert_eq!(run.clone().end(" "), Err(Error::EmptyField("reason")));

        let ended = run.end("the session closed")?;
        assert_eq!(ended.ended(), Some("the session closed"));
        assert_eq!(
            ended.clone().end("again"),
            Err(Error::RunAlreadyEnded(RunId::new(1)))
        );

        let resumed = ended.resume()?;
        assert_eq!(resumed.ended(), None);
        Ok(())
    }

    #[test]
    fn empty_branch_is_refused() -> Result<(), Error> {
        let run = Run::start(RunId::new(1), Actor::person("Ada")?);
        assert_eq!(run.on_branch(""), Err(Error::EmptyField("branch")));
        Ok(())
    }
}
