//! Proofs: what shows a criterion holds, tied to one commit.
//!
//! An author proposes a proof with the level it claims. The host turns the
//! proposal into a [`Proof`] and decides the level: never above what the
//! evidence supports. Once accepted, only someone other than the author can
//! raise the level.

use crate::{
    Actor, CommitSha, CriterionId, Error, IntentKind, Level, Moment, ProofId, RepoPath, Verdict,
    non_empty,
};

/// What backs a proof. Each kind supports at most one level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    /// The author's word. Supports "Claimed".
    Claim {
        /// What the author says.
        note: String,
    },
    /// Code cited at the proof's commit. Supports "Explained".
    CodeCitation {
        /// Where the justification lives, for example `crates/core/src/plan.rs:42`.
        location: String,
        /// Why that code shows the criterion holds.
        explanation: String,
    },
    /// A retained test or execution. Supports "Tested".
    Test {
        /// Test name or command.
        name: String,
    },
    /// Someone other than the author reproduced it end to end. Supports
    /// "Double-checked", and only through [`Proof::raise`].
    Reproduction {
        /// What was reproduced and how.
        report: String,
    },
    /// For a bug: a test that failed before the fix passes after it.
    /// Supports "Fix confirmed", only on a fix.
    FixConfirmed {
        /// The test that reproduces the original failure.
        failing_test: String,
    },
}

impl Evidence {
    /// The highest level this evidence can support.
    pub fn supports(&self) -> Level {
        match self {
            Self::Claim { .. } => Level::T0,
            Self::CodeCitation { .. } => Level::T1,
            Self::Test { .. } => Level::T2,
            Self::Reproduction { .. } => Level::T3,
            Self::FixConfirmed { .. } => Level::T4,
        }
    }

    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::Claim { note } => non_empty("claim", note.as_str()).map(drop),
            Self::CodeCitation {
                location,
                explanation,
            } => {
                non_empty("location", location.as_str())?;
                non_empty("explanation", explanation.as_str()).map(drop)
            }
            Self::Test { name } => non_empty("test name", name.as_str()).map(drop),
            Self::Reproduction { report } => non_empty("report", report.as_str()).map(drop),
            Self::FixConfirmed { failing_test } => {
                non_empty("failing test", failing_test.as_str()).map(drop)
            }
        }
    }
}

/// What an author submits. It carries a claimed level, never a granted one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofProposal {
    /// The criterion this proof is about.
    pub criterion: CriterionId,
    /// The commit the proof is tied to.
    pub commit: CommitSha,
    /// The author's verdict.
    pub verdict: Verdict,
    /// The level the author claims.
    pub claimed_level: Level,
    /// What backs it.
    pub evidence: Evidence,
    /// The files and directories the proof depends on. They do not change
    /// the criterion's state: they are what an alert can point at when
    /// they change after the proof was played (decision 0007).
    pub covers: Vec<RepoPath>,
    /// Who submits it.
    pub author: Actor,
}

/// A proof accepted by the host. Fields are read-only: nothing outside this
/// module sets the level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    id: ProofId,
    criterion: CriterionId,
    commit: CommitSha,
    verdict: Verdict,
    claimed_level: Level,
    level: Level,
    evidence: Vec<Evidence>,
    covers: Vec<RepoPath>,
    author: Actor,
    raised_by: Vec<Actor>,
    recorded_at: Moment,
}

/// Checks that `evidence` may back a proof on an intent of `kind`.
fn check_kind(evidence: &Evidence, kind: IntentKind) -> Result<(), Error> {
    if matches!(evidence, Evidence::FixConfirmed { .. }) && kind != IntentKind::Fix {
        return Err(Error::FixLevelOnFeature);
    }
    Ok(())
}

impl Proof {
    /// The host accepts a proposal. The granted level is the lower of what
    /// the author claims and what the evidence supports. An author cannot
    /// double-check its own work, so a reproduction is refused here.
    ///
    /// `recorded_at` is when the host records it. It is not part of the
    /// proposal: an author does not choose how old its proof is.
    pub fn accept(
        id: ProofId,
        proposal: ProofProposal,
        kind: IntentKind,
        recorded_at: Moment,
    ) -> Result<Self, Error> {
        let ProofProposal {
            criterion,
            commit,
            verdict,
            claimed_level,
            evidence,
            mut covers,
            author,
        } = proposal;
        covers.sort();
        covers.dedup();
        evidence.validate()?;
        check_kind(&evidence, kind)?;
        if matches!(evidence, Evidence::Reproduction { .. }) {
            return Err(Error::IndependentCheckRequired);
        }
        let level = claimed_level.min(evidence.supports());
        Ok(Self {
            id,
            criterion,
            commit,
            verdict,
            claimed_level,
            level,
            evidence: vec![evidence],
            covers,
            author,
            raised_by: Vec::new(),
            recorded_at,
        })
    }

    /// Someone other than the author adds evidence that supports a higher
    /// level, at the same commit. The author never raises its own proof.
    pub fn raise(&mut self, evidence: Evidence, by: &Actor, kind: IntentKind) -> Result<(), Error> {
        if *by == self.author {
            return Err(Error::SelfRaise);
        }
        evidence.validate()?;
        check_kind(&evidence, kind)?;
        let supported = evidence.supports();
        if supported <= self.level {
            return Err(Error::LevelNotRaised {
                current: self.level,
                supported,
            });
        }
        self.level = supported;
        self.evidence.push(evidence);
        self.raised_by.push(by.clone());
        Ok(())
    }

    /// The proof's identifier.
    pub fn id(&self) -> ProofId {
        self.id
    }

    /// The criterion it backs.
    pub fn criterion(&self) -> CriterionId {
        self.criterion
    }

    /// The commit it is tied to.
    pub fn commit(&self) -> &CommitSha {
        &self.commit
    }

    /// When it was recorded, which is when it was last played. A raise adds
    /// evidence at the same commit and does not change it.
    pub fn recorded_at(&self) -> Moment {
        self.recorded_at
    }

    /// The verdict.
    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// The level the author claimed.
    pub fn claimed_level(&self) -> Level {
        self.claimed_level
    }

    /// The level the host granted.
    pub fn level(&self) -> Level {
        self.level
    }

    /// All evidence, first the author's, then each raise in order.
    pub fn evidence(&self) -> &[Evidence] {
        &self.evidence
    }

    /// The files and directories the proof depends on, sorted, without
    /// duplicates. Empty means "not stated".
    pub fn covers(&self) -> &[RepoPath] {
        &self.covers
    }

    /// Who submitted it.
    pub fn author(&self) -> &Actor {
        &self.author
    }

    /// Who raised it, in order.
    pub fn raised_by(&self) -> &[Actor] {
        &self.raised_by
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Moment = Moment::from_unix_seconds(1_800_000_000);

    fn sha() -> Result<CommitSha, Error> {
        CommitSha::parse(&"ab".repeat(20))
    }

    fn test_evidence() -> Evidence {
        Evidence::Test {
            name: "plan::tests::cycles_are_refused".into(),
        }
    }

    fn reproduction() -> Evidence {
        Evidence::Reproduction {
            report: "ran `cargo test` on a clean clone".into(),
        }
    }

    fn proposal(author: Actor, claimed: Level, evidence: Evidence) -> Result<ProofProposal, Error> {
        Ok(ProofProposal {
            criterion: CriterionId::new(1),
            commit: sha()?,
            verdict: Verdict::Established,
            claimed_level: claimed,
            evidence,
            covers: Vec::new(),
            author,
        })
    }

    #[test]
    fn granted_level_never_exceeds_the_evidence() -> Result<(), Error> {
        let p = proposal(Actor::agent("claude")?, Level::T4, test_evidence())?;
        let proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        assert_eq!(proof.claimed_level(), Level::T4);
        assert_eq!(proof.level(), Level::T2);
        Ok(())
    }

    #[test]
    fn granted_level_never_exceeds_the_claim() -> Result<(), Error> {
        let p = proposal(Actor::person("Ada")?, Level::T0, test_evidence())?;
        let proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        assert_eq!(proof.level(), Level::T0);
        Ok(())
    }

    #[test]
    fn people_and_agents_get_the_same_level_for_the_same_evidence() -> Result<(), Error> {
        let by_hand = proposal(Actor::person("Ada")?, Level::T2, test_evidence())?;
        let by_agent = proposal(Actor::agent("claude")?, Level::T2, test_evidence())?;
        let a = Proof::accept(ProofId::new(1), by_hand, IntentKind::Feature, AT)?;
        let b = Proof::accept(ProofId::new(2), by_agent, IntentKind::Feature, AT)?;
        assert_eq!(a.level(), b.level());
        Ok(())
    }

    #[test]
    fn author_cannot_double_check_its_own_work() -> Result<(), Error> {
        let p = proposal(Actor::agent("claude")?, Level::T3, reproduction())?;
        assert_eq!(
            Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT),
            Err(Error::IndependentCheckRequired)
        );
        Ok(())
    }

    #[test]
    fn author_cannot_raise_its_own_proof() -> Result<(), Error> {
        let author = Actor::agent("claude")?;
        let p = proposal(author.clone(), Level::T2, test_evidence())?;
        let mut proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        assert_eq!(
            proof.raise(reproduction(), &author, IntentKind::Feature),
            Err(Error::SelfRaise)
        );
        assert_eq!(proof.level(), Level::T2);
        Ok(())
    }

    #[test]
    fn another_actor_can_raise_with_stronger_evidence() -> Result<(), Error> {
        let p = proposal(Actor::agent("claude")?, Level::T2, test_evidence())?;
        let mut proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        let checker = Actor::agent("checker")?;
        proof.raise(reproduction(), &checker, IntentKind::Feature)?;
        assert_eq!(proof.level(), Level::T3);
        assert_eq!(proof.raised_by(), [checker]);
        assert_eq!(proof.evidence().len(), 2);
        Ok(())
    }

    #[test]
    fn raise_must_go_strictly_higher() -> Result<(), Error> {
        let p = proposal(Actor::agent("claude")?, Level::T2, test_evidence())?;
        let mut proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        let err = proof.raise(test_evidence(), &Actor::person("Ada")?, IntentKind::Feature);
        assert_eq!(
            err,
            Err(Error::LevelNotRaised {
                current: Level::T2,
                supported: Level::T2
            })
        );
        Ok(())
    }

    #[test]
    fn fix_confirmed_only_applies_to_a_fix() -> Result<(), Error> {
        let fix = Evidence::FixConfirmed {
            failing_test: "regression_123".into(),
        };
        let p = proposal(Actor::agent("claude")?, Level::T4, fix.clone())?;
        assert_eq!(
            Proof::accept(ProofId::new(1), p.clone(), IntentKind::Feature, AT),
            Err(Error::FixLevelOnFeature)
        );
        assert_eq!(
            Proof::accept(ProofId::new(1), p, IntentKind::Fix, AT)?.level(),
            Level::T4
        );
        Ok(())
    }

    #[test]
    fn empty_evidence_is_refused() -> Result<(), Error> {
        let p = proposal(
            Actor::agent("claude")?,
            Level::T2,
            Evidence::Test { name: " ".into() },
        )?;
        assert_eq!(
            Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT),
            Err(Error::EmptyField("test name"))
        );
        Ok(())
    }

    #[test]
    fn covered_paths_are_kept_sorted_without_duplicates() -> Result<(), Error> {
        let mut p = proposal(Actor::agent("claude")?, Level::T2, test_evidence())?;
        p.covers = vec![
            RepoPath::parse("src/b.rs")?,
            RepoPath::parse("src/a.rs")?,
            RepoPath::parse("src/b.rs")?,
        ];
        let proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        let covers: Vec<_> = proof.covers().iter().map(RepoPath::as_str).collect();
        assert_eq!(covers, ["src/a.rs", "src/b.rs"]);
        Ok(())
    }

    #[test]
    fn proof_keeps_its_commit() -> Result<(), Error> {
        let p = proposal(Actor::agent("claude")?, Level::T2, test_evidence())?;
        let proof = Proof::accept(ProofId::new(1), p, IntentKind::Feature, AT)?;
        assert_eq!(proof.commit(), &sha()?);
        Ok(())
    }
}
