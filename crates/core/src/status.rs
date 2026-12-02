//! The state of a criterion, derived from its proofs alone. Nobody sets it
//! by hand.
//!
//! A proof is a dated fact, tied to a commit: it stays true and it gets
//! old. Playing it again records a new proof at a newer commit. A change of
//! files does not reopen a criterion (decision 0007), so nothing here asks
//! what changed in a repository: a project without one is judged the same.

use crate::{CommitSha, Level, Moment, Proof, ProofId, Verdict};

/// Why a criterion has the state it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// Nothing was ever submitted.
    NoProof,
    /// This proof decides the state.
    Proof {
        /// The deciding proof.
        proof: ProofId,
        /// The commit it was played at.
        commit: CommitSha,
        /// When it was played.
        recorded_at: Moment,
    },
}

/// The derived state of one criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionStatus {
    verdict: Verdict,
    level: Option<Level>,
    basis: Basis,
}

impl CriterionStatus {
    /// The verdict to show.
    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// The level reached, when there is a proof.
    pub fn level(&self) -> Option<Level> {
        self.level
    }

    /// Why.
    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// The commit the deciding proof was played at. A state is never shown
    /// without it: an old proof must look old.
    pub fn played_at(&self) -> Option<&CommitSha> {
        match &self.basis {
            Basis::NoProof => None,
            Basis::Proof { commit, .. } => Some(commit),
        }
    }

    /// When the deciding proof was played.
    pub fn recorded_at(&self) -> Option<Moment> {
        match &self.basis {
            Basis::NoProof => None,
            Basis::Proof { recorded_at, .. } => Some(*recorded_at),
        }
    }

    /// One line in plain words, as seen at `now`: the verdict, the level,
    /// the commit and the age of the deciding proof, and what is missing.
    /// For example `Done · Tested at a1b2c3d, 12 days ago` or
    /// `To do · No proof yet.`
    pub fn summary(&self, now: Moment) -> String {
        let mut line = self.verdict.label().to_owned();
        if let Some(level) = self.level {
            line.push_str(" · ");
            line.push_str(level.label());
        }
        if let Basis::Proof {
            commit,
            recorded_at,
            ..
        } = &self.basis
        {
            line.push_str(" at ");
            line.push_str(commit.short());
            line.push_str(", ");
            line.push_str(&recorded_at.ago(now));
        }
        if let Some(owed) = self.owed() {
            line.push_str(" · ");
            line.push_str(&owed);
        }
        line
    }

    /// In plain words, what is missing for the criterion to be done. `None`
    /// when it is done.
    pub fn owed(&self) -> Option<String> {
        match (&self.basis, self.verdict) {
            (Basis::NoProof, _) => Some("No proof yet.".into()),
            (Basis::Proof { .. }, Verdict::Established) => None,
            (Basis::Proof { .. }, Verdict::Owed) => Some("The author says work remains.".into()),
            (Basis::Proof { .. }, Verdict::Invalid) => {
                Some("A gap was found in the reasoning.".into())
            }
            (Basis::Proof { .. }, Verdict::Broken) => Some("A failing case is confirmed.".into()),
        }
    }
}

fn is_finding(verdict: Verdict) -> bool {
    matches!(verdict, Verdict::Invalid | Verdict::Broken)
}

/// Derives a criterion's state from all of its proofs, oldest first.
///
/// The latest proof decides, with two exceptions: a finding (gap or failing
/// case) is not cleared by a later proof of a lower level, and a proof does
/// not lower the level of an earlier one with the same verdict.
///
/// Without any proof, work is owed.
pub fn criterion_status(proofs: &[Proof]) -> CriterionStatus {
    let mut deciding: Option<&Proof> = None;
    for proof in proofs {
        let keep_earlier = deciding.is_some_and(|earlier| {
            let weaker = proof.level() < earlier.level();
            let clears_a_finding = is_finding(earlier.verdict()) && !is_finding(proof.verdict());
            weaker && (clears_a_finding || earlier.verdict() == proof.verdict())
        });
        if !keep_earlier {
            deciding = Some(proof);
        }
    }
    match deciding {
        Some(proof) => CriterionStatus {
            verdict: proof.verdict(),
            level: Some(proof.level()),
            basis: Basis::Proof {
                proof: proof.id(),
                commit: proof.commit().clone(),
                recorded_at: proof.recorded_at(),
            },
        },
        None => CriterionStatus {
            verdict: Verdict::Owed,
            level: None,
            basis: Basis::NoProof,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, CriterionId, Error, Evidence, IntentKind, ProofProposal, RepoPath};

    fn sha(c: char) -> Result<CommitSha, Error> {
        CommitSha::parse(&c.to_string().repeat(40))
    }

    fn evidence(level: Level) -> Evidence {
        match level {
            Level::T0 => Evidence::Claim {
                note: "done".into(),
            },
            Level::T1 => Evidence::CodeCitation {
                location: "src/a.rs:1".into(),
                explanation: "see".into(),
            },
            _ => Evidence::Test { name: "t".into() },
        }
    }

    fn proof(id: u64, at: char, verdict: Verdict, level: Level) -> Result<Proof, Error> {
        let proposal = ProofProposal {
            criterion: CriterionId::new(1),
            commit: sha(at)?,
            verdict,
            claimed_level: level,
            evidence: evidence(level),
            covers: vec![RepoPath::parse("src/a.rs")?],
            author: Actor::agent("claude")?,
        };
        Proof::accept(ProofId::new(id), proposal, IntentKind::Feature, day(id))
    }

    /// Proof `n` is recorded on day `n`.
    fn day(n: u64) -> Moment {
        Moment::from_unix_seconds(1_800_000_000 + n * 86_400)
    }

    fn decided_by(id: u64, at: char) -> Result<Basis, Error> {
        Ok(Basis::Proof {
            proof: ProofId::new(id),
            commit: sha(at)?,
            recorded_at: day(id),
        })
    }

    const DONE: Verdict = Verdict::Established;

    #[test]
    fn no_proof_means_work_is_owed() {
        let status = criterion_status(&[]);
        assert_eq!(status.verdict(), Verdict::Owed);
        assert_eq!(status.level(), None);
        assert_eq!(status.basis(), &Basis::NoProof);
        assert_eq!(status.played_at(), None);
        assert_eq!(status.recorded_at(), None);
        assert_eq!(status.owed().as_deref(), Some("No proof yet."));
    }

    #[test]
    fn the_summary_line_says_the_commit_and_the_age_in_plain_words() -> Result<(), Error> {
        let done = [proof(1, 'a', DONE, Level::T2)?];
        assert_eq!(
            criterion_status(&done).summary(day(13)),
            "Done · Tested at aaaaaaa, 12 days ago"
        );
        // Played a moment ago, it still says so: the age is never left out.
        assert_eq!(
            criterion_status(&done).summary(day(1)),
            "Done · Tested at aaaaaaa, just now"
        );
        assert_eq!(
            criterion_status(&[]).summary(day(13)),
            "To do · No proof yet."
        );
        let broken = [proof(1, 'b', Verdict::Broken, Level::T2)?];
        assert_eq!(
            criterion_status(&broken).summary(day(3)),
            "Broken · Tested at bbbbbbb, 2 days ago · A failing case is confirmed."
        );
        Ok(())
    }

    #[test]
    fn a_proof_decides_and_carries_the_commit_it_was_played_at() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2)?];
        let status = criterion_status(&proofs);
        assert_eq!(status.verdict(), DONE);
        assert_eq!(status.level(), Some(Level::T2));
        assert_eq!(status.basis(), &decided_by(1, 'a')?);
        assert_eq!(status.played_at(), Some(&sha('a')?));
        assert_eq!(status.recorded_at(), Some(day(1)));
        assert_eq!(status.owed(), None);
        Ok(())
    }

    #[test]
    fn the_state_does_not_depend_on_any_repository() -> Result<(), Error> {
        // The proof names a file. Nothing here can ask whether it changed:
        // the proof stays what it was, at the commit it was played at.
        let proofs = [proof(1, 'a', DONE, Level::T2)?];
        assert!(!proofs[0].covers().is_empty());
        assert_eq!(criterion_status(&proofs).verdict(), DONE);
        Ok(())
    }

    #[test]
    fn playing_a_proof_again_moves_the_criterion_to_the_newer_commit() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2)?,
            proof(2, 'b', DONE, Level::T2)?,
        ];
        let status = criterion_status(&proofs);
        assert_eq!(status.verdict(), DONE);
        assert_eq!(status.basis(), &decided_by(2, 'b')?);
        Ok(())
    }

    #[test]
    fn a_later_failing_case_overrides_an_earlier_done() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2)?,
            proof(2, 'b', Verdict::Broken, Level::T2)?,
        ];
        let status = criterion_status(&proofs);
        assert_eq!(status.verdict(), Verdict::Broken);
        assert_eq!(status.played_at(), Some(&sha('b')?));
        assert_eq!(
            status.owed().as_deref(),
            Some("A failing case is confirmed.")
        );
        Ok(())
    }

    #[test]
    fn a_weaker_claim_does_not_clear_a_finding_but_an_equal_proof_does() -> Result<(), Error> {
        let broken = proof(1, 'a', Verdict::Broken, Level::T2)?;
        let claim = proof(2, 'b', DONE, Level::T0)?;
        let tested = proof(3, 'c', DONE, Level::T2)?;

        let still_broken = criterion_status(&[broken.clone(), claim.clone()]);
        assert_eq!(still_broken.verdict(), Verdict::Broken);
        assert_eq!(still_broken.basis(), &decided_by(1, 'a')?);

        let fixed = criterion_status(&[broken, claim, tested]);
        assert_eq!(fixed.verdict(), DONE);
        assert_eq!(fixed.level(), Some(Level::T2));
        assert_eq!(fixed.basis(), &decided_by(3, 'c')?);
        Ok(())
    }

    #[test]
    fn a_later_weaker_proof_does_not_lower_the_level() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2)?,
            proof(2, 'b', DONE, Level::T0)?,
        ];
        let status = criterion_status(&proofs);
        assert_eq!(status.level(), Some(Level::T2));
        // The commit shown is the one of the proof that decides.
        assert_eq!(status.played_at(), Some(&sha('a')?));
        Ok(())
    }
}
