//! Signals.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// Anything that could become work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    /// The signal's number in its project.
    pub id: u64,
    /// What was noticed.
    pub summary: String,
    /// Who or what filed it.
    pub source: Actor,
}

impl From<&tramed_core::Signal> for Signal {
    fn from(signal: &tramed_core::Signal) -> Self {
        Self {
            id: signal.id().get(),
            summary: signal.summary().to_owned(),
            source: signal.source().into(),
        }
    }
}

impl TryFrom<Signal> for tramed_core::Signal {
    type Error = InvalidData;

    fn try_from(signal: Signal) -> Result<Self, InvalidData> {
        Ok(Self::file(
            tramed_core::SignalId::new(signal.id),
            signal.summary,
            signal.source.try_into()?,
        )?)
    }
}
