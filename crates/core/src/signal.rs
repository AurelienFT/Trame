//! Signals: anything that could become work. Triage comes later.

use crate::{Actor, Error, SignalId, non_empty};

/// Something noticed by a person, an agent or an integration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    id: SignalId,
    summary: String,
    source: Actor,
}

impl Signal {
    /// Files a signal. Anyone can.
    pub fn file(id: SignalId, summary: impl Into<String>, source: Actor) -> Result<Self, Error> {
        Ok(Self {
            id,
            summary: non_empty("summary", summary)?,
            source,
        })
    }

    /// The signal's identifier.
    pub fn id(&self) -> SignalId {
        self.id
    }

    /// What was noticed.
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// Who or what noticed it.
    pub fn source(&self) -> &Actor {
        &self.source
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anyone_can_file_a_signal() -> Result<(), Error> {
        for source in [
            Actor::person("Ada")?,
            Actor::agent("claude")?,
            Actor::integration("sentry")?,
        ] {
            let s = Signal::file(SignalId::new(1), "panic in init", source.clone())?;
            assert_eq!(s.source(), &source);
        }
        Ok(())
    }

    #[test]
    fn summary_is_required() -> Result<(), Error> {
        assert_eq!(
            Signal::file(SignalId::new(1), "\n", Actor::agent("claude")?),
            Err(Error::EmptyField("summary"))
        );
        Ok(())
    }
}
