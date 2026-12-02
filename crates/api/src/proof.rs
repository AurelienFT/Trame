//! Proofs, and what they are made of.

use serde::{Deserialize, Serialize};

use crate::{Actor, InvalidData};

/// What a proof says about its criterion. Travels as the internal code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The reasoning held up when challenged.
    Established,
    /// Work remains.
    Owed,
    /// The reasoning misses a case.
    Invalid,
    /// A failing case is confirmed.
    Broken,
}

/// How strongly something is established. Travels as the internal code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    /// The author says it is done.
    T0,
    /// Justified by code cited at a pinned commit.
    T1,
    /// A retained test or execution demonstrates it.
    T2,
    /// A second agent reproduces it end to end.
    T3,
    /// For a bug: the fix is proven under the failing conditions.
    T4,
}

/// One piece of evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    /// The author's word.
    Claim {
        /// What the author says.
        note: String,
    },
    /// Code cited at the proof's commit.
    CodeCitation {
        /// Where the code is.
        location: String,
        /// Why it shows the criterion holds.
        explanation: String,
    },
    /// A retained test.
    Test {
        /// The test's name.
        name: String,
    },
    /// Someone else reproduced the result.
    Reproduction {
        /// What they did and saw.
        report: String,
    },
    /// A fix proven under the failing conditions.
    FixConfirmed {
        /// The test that failed before the fix.
        failing_test: String,
    },
}

/// What an author submits. The host decides the level it gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofProposal {
    /// The criterion it is about.
    pub criterion: u64,
    /// The full commit SHA it is tied to.
    pub commit: String,
    /// What it says about the criterion.
    pub verdict: Verdict,
    /// The level the author asks for.
    pub claimed_level: Level,
    /// What backs it.
    pub evidence: Evidence,
    /// The paths in the repository the proof depends on.
    #[serde(default)]
    pub covers: Vec<String>,
    /// Who submits it.
    pub author: Actor,
}

/// An accepted proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// The proof's number in its project.
    pub id: u64,
    /// The criterion it is about.
    pub criterion: u64,
    /// The full commit SHA it is tied to.
    pub commit: String,
    /// What it says about the criterion.
    pub verdict: Verdict,
    /// The level the author asked for.
    pub claimed_level: Level,
    /// The level the host granted. It must follow from the evidence.
    pub level: Level,
    /// The evidence, oldest first. The first piece is the author's.
    pub evidence: Vec<Evidence>,
    /// The paths in the repository the proof depends on.
    #[serde(default)]
    pub covers: Vec<String>,
    /// Who submitted it.
    pub author: Actor,
    /// Who added each later piece of evidence, in the same order.
    #[serde(default)]
    pub raised_by: Vec<Actor>,
    /// When the server recorded it, which is when it was last played:
    /// seconds since 1970-01-01 00:00:00 UTC.
    pub recorded_at: u64,
}

impl From<tramed_core::Verdict> for Verdict {
    fn from(verdict: tramed_core::Verdict) -> Self {
        match verdict {
            tramed_core::Verdict::Established => Self::Established,
            tramed_core::Verdict::Owed => Self::Owed,
            tramed_core::Verdict::Invalid => Self::Invalid,
            tramed_core::Verdict::Broken => Self::Broken,
        }
    }
}

impl From<Verdict> for tramed_core::Verdict {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Established => Self::Established,
            Verdict::Owed => Self::Owed,
            Verdict::Invalid => Self::Invalid,
            Verdict::Broken => Self::Broken,
        }
    }
}

impl From<tramed_core::Level> for Level {
    fn from(level: tramed_core::Level) -> Self {
        match level {
            tramed_core::Level::T0 => Self::T0,
            tramed_core::Level::T1 => Self::T1,
            tramed_core::Level::T2 => Self::T2,
            tramed_core::Level::T3 => Self::T3,
            tramed_core::Level::T4 => Self::T4,
        }
    }
}

impl From<Level> for tramed_core::Level {
    fn from(level: Level) -> Self {
        match level {
            Level::T0 => Self::T0,
            Level::T1 => Self::T1,
            Level::T2 => Self::T2,
            Level::T3 => Self::T3,
            Level::T4 => Self::T4,
        }
    }
}

impl From<&tramed_core::Evidence> for Evidence {
    fn from(evidence: &tramed_core::Evidence) -> Self {
        match evidence.clone() {
            tramed_core::Evidence::Claim { note } => Self::Claim { note },
            tramed_core::Evidence::CodeCitation {
                location,
                explanation,
            } => Self::CodeCitation {
                location,
                explanation,
            },
            tramed_core::Evidence::Test { name } => Self::Test { name },
            tramed_core::Evidence::Reproduction { report } => Self::Reproduction { report },
            tramed_core::Evidence::FixConfirmed { failing_test } => {
                Self::FixConfirmed { failing_test }
            }
        }
    }
}

impl From<Evidence> for tramed_core::Evidence {
    /// Evidence is checked when a proof accepts it, not before.
    fn from(evidence: Evidence) -> Self {
        match evidence {
            Evidence::Claim { note } => Self::Claim { note },
            Evidence::CodeCitation {
                location,
                explanation,
            } => Self::CodeCitation {
                location,
                explanation,
            },
            Evidence::Test { name } => Self::Test { name },
            Evidence::Reproduction { report } => Self::Reproduction { report },
            Evidence::FixConfirmed { failing_test } => Self::FixConfirmed { failing_test },
        }
    }
}

fn paths(covers: Vec<String>) -> Result<Vec<tramed_core::RepoPath>, InvalidData> {
    covers
        .iter()
        .map(|path| tramed_core::RepoPath::parse(path).map_err(InvalidData::from))
        .collect()
}

impl From<&tramed_core::ProofProposal> for ProofProposal {
    fn from(proposal: &tramed_core::ProofProposal) -> Self {
        Self {
            criterion: proposal.criterion.get(),
            commit: proposal.commit.as_str().to_owned(),
            verdict: proposal.verdict.into(),
            claimed_level: proposal.claimed_level.into(),
            evidence: (&proposal.evidence).into(),
            covers: proposal
                .covers
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            author: (&proposal.author).into(),
        }
    }
}

impl TryFrom<ProofProposal> for tramed_core::ProofProposal {
    type Error = InvalidData;

    /// Checks the commit and the paths. The evidence is checked when the
    /// host accepts the proposal.
    fn try_from(proposal: ProofProposal) -> Result<Self, InvalidData> {
        Ok(Self {
            criterion: tramed_core::CriterionId::new(proposal.criterion),
            commit: tramed_core::CommitSha::parse(&proposal.commit)?,
            verdict: proposal.verdict.into(),
            claimed_level: proposal.claimed_level.into(),
            evidence: proposal.evidence.into(),
            covers: paths(proposal.covers)?,
            author: proposal.author.try_into()?,
        })
    }
}

impl From<&tramed_core::Proof> for Proof {
    fn from(proof: &tramed_core::Proof) -> Self {
        Self {
            id: proof.id().get(),
            criterion: proof.criterion().get(),
            commit: proof.commit().as_str().to_owned(),
            verdict: proof.verdict().into(),
            claimed_level: proof.claimed_level().into(),
            level: proof.level().into(),
            evidence: proof.evidence().iter().map(Evidence::from).collect(),
            covers: proof
                .covers()
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            author: proof.author().into(),
            raised_by: proof.raised_by().iter().map(Actor::from).collect(),
            recorded_at: proof.recorded_at().unix_seconds(),
        }
    }
}

impl TryFrom<Proof> for tramed_core::Proof {
    type Error = InvalidData;

    /// Replays the proof: accepted with its first piece of evidence, then
    /// raised once per later piece by whoever added it. The level is not
    /// taken from the data: it is worked out again, and data that states
    /// another level is refused. So is a raise by the proof's own author.
    ///
    /// The domain needs to know whether the intent is a bug fix, to allow
    /// "Fix confirmed" evidence. The proof does not carry its intent. A
    /// stored proof with that evidence can only belong to a fix, and for any
    /// other evidence the kind changes nothing, so the kind is read from the
    /// evidence. The check itself is the server's, when the proof is
    /// written.
    fn try_from(proof: Proof) -> Result<Self, InvalidData> {
        let kind = if proof
            .evidence
            .iter()
            .any(|evidence| matches!(evidence, Evidence::FixConfirmed { .. }))
        {
            tramed_core::IntentKind::Fix
        } else {
            tramed_core::IntentKind::Feature
        };
        let mut evidence = proof.evidence.into_iter().map(tramed_core::Evidence::from);
        let Some(first) = evidence.next() else {
            return Err(InvalidData::Inconsistent("a proof has no evidence"));
        };
        if evidence.len() != proof.raised_by.len() {
            return Err(InvalidData::Inconsistent(
                "a proof does not say who added each later piece of evidence",
            ));
        }
        let proposal = tramed_core::ProofProposal {
            criterion: tramed_core::CriterionId::new(proof.criterion),
            commit: tramed_core::CommitSha::parse(&proof.commit)?,
            verdict: proof.verdict.into(),
            claimed_level: proof.claimed_level.into(),
            evidence: first,
            covers: paths(proof.covers)?,
            author: proof.author.try_into()?,
        };
        let mut rebuilt = Self::accept(
            tramed_core::ProofId::new(proof.id),
            proposal,
            kind,
            tramed_core::Moment::from_unix_seconds(proof.recorded_at),
        )?;
        for (later, by) in evidence.zip(proof.raised_by) {
            rebuilt.raise(later, &by.try_into()?, kind)?;
        }
        if rebuilt.level() != proof.level.into() {
            return Err(InvalidData::Inconsistent(
                "a proof's level does not follow from its evidence",
            ));
        }
        Ok(rebuilt)
    }
}
