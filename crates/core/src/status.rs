//! The state of a criterion, derived from its proofs and from what changed
//! since. Nobody sets it by hand.
//!
//! A proof is tied to a commit. Looked at from a later commit, it still
//! counts only if nothing it depends on changed in between. A commit
//! therefore reopens only the criteria whose proofs it touches.

use crate::{CommitSha, Level, Proof, ProofId, RepoPath, Verdict};

/// What changed in the repository between a proof's commit and the commit
/// being looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes {
    /// Same commit, or no file changed.
    None,
    /// These files changed.
    Files(Vec<RepoPath>),
    /// It cannot be told: the proof's commit is not an ancestor of the one
    /// being looked at, or the history is not available.
    Unknown,
}

/// Where the answer to "what changed since" comes from. Implemented with git
/// on the machine that has the repository.
pub trait History {
    /// What changed from `from` (a proof's commit) to `to`.
    fn changes(&self, from: &CommitSha, to: &CommitSha) -> Changes;
}

/// Why a criterion has the state it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// Nothing was ever submitted.
    NoProof,
    /// This proof still counts and decides the state.
    Proof {
        /// The deciding proof.
        proof: ProofId,
    },
    /// The last proof no longer counts: files it depends on changed.
    Reopened {
        /// The proof that was overtaken.
        proof: ProofId,
        /// The changed files it depends on.
        touched: Vec<RepoPath>,
    },
    /// It cannot be told whether the last proof still counts. This is not
    /// "nothing to report".
    NotObserved {
        /// The proof in question.
        proof: ProofId,
    },
}

/// The derived state of one criterion at one commit.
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

    /// The level reached, when a proof still counts.
    pub fn level(&self) -> Option<Level> {
        self.level
    }

    /// Why.
    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// One line in plain words: the verdict, the level when a proof counts,
    /// and what is missing. For example `Done · Tested` or
    /// `To do · No proof yet.`
    pub fn summary(&self) -> String {
        let mut line = self.verdict.label().to_owned();
        if let Some(level) = self.level {
            line.push_str(" · ");
            line.push_str(level.label());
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
            (Basis::Reopened { touched, .. }, _) => {
                const SHOWN: usize = 3;
                let mut names: Vec<&str> =
                    touched.iter().take(SHOWN).map(RepoPath::as_str).collect();
                let more = touched.len().saturating_sub(SHOWN);
                let extra = format!("and {more} more");
                if more > 0 {
                    names.push(&extra);
                }
                Some(format!("Changed since the last proof: {}.", names.join(", ")))
            }
            (Basis::NotObserved { .. }, _) => Some(
                "Not observed at this commit: it cannot be told whether the last proof still holds."
                    .into(),
            ),
        }
    }
}

fn is_finding(verdict: Verdict) -> bool {
    matches!(verdict, Verdict::Invalid | Verdict::Broken)
}

/// Derives a criterion's state at `head` from all of its proofs, oldest
/// first.
///
/// - A proof counts at `head` if no file it depends on changed since its
///   commit. A proof that names no file depends on everything.
/// - Among the proofs that count, the latest decides, with two exceptions:
///   a finding (gap or failing case) is not cleared by a later proof of a
///   lower level, and a proof does not lower the level of an earlier one
///   with the same verdict.
/// - A finding whose commit cannot be related to `head` is not ignored: it
///   makes the criterion "not observed", unless a later proof of at least
///   its level counts. A positive proof in the same situation adds nothing
///   and takes nothing away.
/// - If none counts, work is owed, and the basis says why.
pub fn criterion_status(
    proofs: &[Proof],
    head: &CommitSha,
    history: &(impl History + ?Sized),
) -> CriterionStatus {
    let mut deciding: Option<&Proof> = None;
    let mut reopened: Option<(ProofId, Vec<RepoPath>)> = None;
    let mut not_observed: Option<ProofId> = None;
    // A gap or failing case that may or may not apply at `head`.
    let mut open_finding: Option<&Proof> = None;

    for proof in proofs {
        let touched = match history.changes(proof.commit(), head) {
            Changes::Unknown => {
                not_observed = Some(proof.id());
                if is_finding(proof.verdict()) {
                    open_finding = Some(proof);
                }
                continue;
            }
            Changes::None => Vec::new(),
            Changes::Files(changed) if proof.covers().is_empty() => changed,
            Changes::Files(changed) => changed
                .into_iter()
                .filter(|file| proof.covers().iter().any(|c| c.covers(file)))
                .collect(),
        };
        if !touched.is_empty() {
            reopened = Some((proof.id(), touched));
            continue;
        }
        if open_finding.is_some_and(|finding| proof.level() >= finding.level()) {
            open_finding = None;
        }
        let keep_earlier = deciding.is_some_and(|earlier| {
            let weaker = proof.level() < earlier.level();
            let clears_a_finding = is_finding(earlier.verdict()) && !is_finding(proof.verdict());
            weaker && (clears_a_finding || earlier.verdict() == proof.verdict())
        });
        if !keep_earlier {
            deciding = Some(proof);
        }
    }

    if let Some(finding) = open_finding {
        return CriterionStatus {
            verdict: Verdict::Owed,
            level: None,
            basis: Basis::NotObserved {
                proof: finding.id(),
            },
        };
    }
    if let Some(proof) = deciding {
        return CriterionStatus {
            verdict: proof.verdict(),
            level: Some(proof.level()),
            basis: Basis::Proof { proof: proof.id() },
        };
    }
    let basis = match (reopened, not_observed) {
        (Some((proof, touched)), _) => Basis::Reopened { proof, touched },
        (None, Some(proof)) => Basis::NotObserved { proof },
        (None, None) => Basis::NoProof,
    };
    CriterionStatus {
        verdict: Verdict::Owed,
        level: None,
        basis,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::{Actor, CriterionId, Error, Evidence, IntentKind, ProofProposal};

    /// History given by hand: what changed from each commit to the head.
    #[derive(Default)]
    struct Fake(HashMap<String, Changes>);

    impl Fake {
        fn with(mut self, from: &CommitSha, changes: Changes) -> Self {
            self.0.insert(from.as_str().to_owned(), changes);
            self
        }
    }

    impl History for Fake {
        fn changes(&self, from: &CommitSha, to: &CommitSha) -> Changes {
            if from == to {
                return Changes::None;
            }
            self.0
                .get(from.as_str())
                .cloned()
                .unwrap_or(Changes::Unknown)
        }
    }

    fn sha(c: char) -> Result<CommitSha, Error> {
        CommitSha::parse(&c.to_string().repeat(40))
    }

    fn paths(list: &[&str]) -> Result<Vec<RepoPath>, Error> {
        list.iter().map(|p| RepoPath::parse(p)).collect()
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

    fn proof(
        id: u64,
        at: char,
        verdict: Verdict,
        level: Level,
        covers: &[&str],
    ) -> Result<Proof, Error> {
        let proposal = ProofProposal {
            criterion: CriterionId::new(1),
            commit: sha(at)?,
            verdict,
            claimed_level: level,
            evidence: evidence(level),
            covers: paths(covers)?,
            author: Actor::agent("claude")?,
        };
        Proof::accept(ProofId::new(id), proposal, IntentKind::Feature)
    }

    const DONE: Verdict = Verdict::Established;

    #[test]
    fn no_proof_means_work_is_owed() -> Result<(), Error> {
        let status = criterion_status(&[], &sha('a')?, &Fake::default());
        assert_eq!(status.verdict(), Verdict::Owed);
        assert_eq!(status.level(), None);
        assert_eq!(status.basis(), &Basis::NoProof);
        assert_eq!(status.owed().as_deref(), Some("No proof yet."));
        Ok(())
    }

    #[test]
    fn the_summary_line_uses_plain_words_only() -> Result<(), Error> {
        let done = [proof(1, 'a', DONE, Level::T2, &[])?];
        assert_eq!(
            criterion_status(&done, &sha('a')?, &Fake::default()).summary(),
            "Done · Tested"
        );
        assert_eq!(
            criterion_status(&[], &sha('a')?, &Fake::default()).summary(),
            "To do · No proof yet."
        );
        let broken = [proof(1, 'a', Verdict::Broken, Level::T2, &[])?];
        assert_eq!(
            criterion_status(&broken, &sha('a')?, &Fake::default()).summary(),
            "Broken · Tested · A failing case is confirmed."
        );
        Ok(())
    }

    #[test]
    fn a_proof_at_the_same_commit_decides() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2, &["src/a.rs"])?];
        let status = criterion_status(&proofs, &sha('a')?, &Fake::default());
        assert_eq!(status.verdict(), DONE);
        assert_eq!(status.level(), Some(Level::T2));
        assert_eq!(
            status.basis(),
            &Basis::Proof {
                proof: ProofId::new(1)
            }
        );
        assert_eq!(status.owed(), None);
        Ok(())
    }

    #[test]
    fn a_commit_that_touches_other_files_does_not_reopen() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2, &["crates/core"])?];
        let history = Fake::default().with(
            &sha('a')?,
            Changes::Files(paths(&["docs/x.md", "crates/core-utils/a.rs"])?),
        );
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert_eq!(status.verdict(), DONE);
        assert_eq!(status.level(), Some(Level::T2));
        Ok(())
    }

    #[test]
    fn a_commit_that_touches_a_covered_file_reopens_and_says_which() -> Result<(), Error> {
        let proofs = [proof(
            1,
            'a',
            DONE,
            Level::T2,
            &["crates/core", "README.md"],
        )?];
        let changed = paths(&["docs/x.md", "crates/core/src/plan.rs"])?;
        let history = Fake::default().with(&sha('a')?, Changes::Files(changed));
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert_eq!(status.verdict(), Verdict::Owed);
        assert_eq!(status.level(), None);
        assert_eq!(
            status.basis(),
            &Basis::Reopened {
                proof: ProofId::new(1),
                touched: paths(&["crates/core/src/plan.rs"])?
            }
        );
        assert_eq!(
            status.owed().as_deref(),
            Some("Changed since the last proof: crates/core/src/plan.rs.")
        );
        Ok(())
    }

    #[test]
    fn a_proof_that_names_no_file_is_reopened_by_any_change() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2, &[])?];
        let history = Fake::default().with(&sha('a')?, Changes::Files(paths(&["docs/x.md"])?));
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert!(matches!(status.basis(), Basis::Reopened { .. }));

        let quiet = Fake::default().with(&sha('a')?, Changes::None);
        assert_eq!(
            criterion_status(&proofs, &sha('b')?, &quiet).verdict(),
            DONE
        );
        Ok(())
    }

    #[test]
    fn unknown_history_is_not_observed_and_never_done() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2, &["src"])?];
        let status = criterion_status(&proofs, &sha('b')?, &Fake::default());
        assert_eq!(status.verdict(), Verdict::Owed);
        assert_eq!(
            status.basis(),
            &Basis::NotObserved {
                proof: ProofId::new(1)
            }
        );
        let owed = status.owed().unwrap_or_default();
        assert!(owed.starts_with("Not observed"), "{owed}");
        Ok(())
    }

    #[test]
    fn a_later_finding_that_cannot_be_placed_is_not_hidden_by_an_earlier_done() -> Result<(), Error>
    {
        // 'f' is a commit the history knows nothing about.
        let proofs = [
            proof(1, 'a', DONE, Level::T2, &[])?,
            proof(2, 'f', Verdict::Broken, Level::T2, &[])?,
        ];
        let status = criterion_status(&proofs, &sha('a')?, &Fake::default());
        assert_eq!(status.verdict(), Verdict::Owed);
        assert_eq!(status.level(), None);
        assert_eq!(
            status.basis(),
            &Basis::NotObserved {
                proof: ProofId::new(2)
            }
        );
        Ok(())
    }

    #[test]
    fn a_later_positive_proof_that_cannot_be_placed_changes_nothing() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2, &[])?,
            proof(2, 'f', DONE, Level::T2, &[])?,
        ];
        let status = criterion_status(&proofs, &sha('a')?, &Fake::default());
        assert_eq!(status.verdict(), DONE);
        assert_eq!(
            status.basis(),
            &Basis::Proof {
                proof: ProofId::new(1)
            }
        );
        Ok(())
    }

    #[test]
    fn an_unplaced_finding_is_cleared_only_by_a_later_proof_of_its_level() -> Result<(), Error> {
        let finding = proof(1, 'f', Verdict::Broken, Level::T2, &[])?;
        let claim = proof(2, 'a', DONE, Level::T0, &[])?;
        let tested = proof(3, 'a', DONE, Level::T2, &[])?;
        let head = sha('a')?;

        let weak = criterion_status(&[finding.clone(), claim.clone()], &head, &Fake::default());
        assert_eq!(
            weak.basis(),
            &Basis::NotObserved {
                proof: ProofId::new(1)
            }
        );

        let strong = criterion_status(&[finding, claim, tested], &head, &Fake::default());
        assert_eq!(strong.verdict(), DONE);
        assert_eq!(strong.level(), Some(Level::T2));
        Ok(())
    }

    #[test]
    fn a_new_proof_after_a_reopening_closes_it_again() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2, &["src"])?,
            proof(2, 'b', DONE, Level::T2, &["src"])?,
        ];
        let history = Fake::default().with(&sha('a')?, Changes::Files(paths(&["src/a.rs"])?));
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert_eq!(status.verdict(), DONE);
        assert_eq!(
            status.basis(),
            &Basis::Proof {
                proof: ProofId::new(2)
            }
        );
        Ok(())
    }

    #[test]
    fn a_later_failing_case_overrides_an_earlier_done() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2, &[])?,
            proof(2, 'a', Verdict::Broken, Level::T2, &[])?,
        ];
        let status = criterion_status(&proofs, &sha('a')?, &Fake::default());
        assert_eq!(status.verdict(), Verdict::Broken);
        assert_eq!(
            status.owed().as_deref(),
            Some("A failing case is confirmed.")
        );
        Ok(())
    }

    #[test]
    fn a_weaker_claim_does_not_clear_a_finding_but_an_equal_proof_does() -> Result<(), Error> {
        let broken = proof(1, 'a', Verdict::Broken, Level::T2, &[])?;
        let claim = proof(2, 'a', DONE, Level::T0, &[])?;
        let tested = proof(3, 'a', DONE, Level::T2, &[])?;
        let head = sha('a')?;

        let still_broken =
            criterion_status(&[broken.clone(), claim.clone()], &head, &Fake::default());
        assert_eq!(still_broken.verdict(), Verdict::Broken);
        assert_eq!(
            still_broken.basis(),
            &Basis::Proof {
                proof: ProofId::new(1)
            }
        );

        let fixed = criterion_status(&[broken, claim, tested], &head, &Fake::default());
        assert_eq!(fixed.verdict(), DONE);
        assert_eq!(fixed.level(), Some(Level::T2));
        Ok(())
    }

    #[test]
    fn a_later_weaker_proof_does_not_lower_the_level() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T2, &[])?,
            proof(2, 'a', DONE, Level::T0, &[])?,
        ];
        let status = criterion_status(&proofs, &sha('a')?, &Fake::default());
        assert_eq!(status.level(), Some(Level::T2));
        Ok(())
    }

    #[test]
    fn a_proof_that_still_counts_wins_over_one_that_was_overtaken() -> Result<(), Error> {
        let proofs = [
            proof(1, 'a', DONE, Level::T1, &["src/a.rs"])?,
            proof(2, 'a', DONE, Level::T2, &["src/b.rs"])?,
        ];
        let history = Fake::default().with(&sha('a')?, Changes::Files(paths(&["src/b.rs"])?));
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert_eq!(status.verdict(), DONE);
        assert_eq!(status.level(), Some(Level::T1));
        assert_eq!(
            status.basis(),
            &Basis::Proof {
                proof: ProofId::new(1)
            }
        );
        Ok(())
    }

    #[test]
    fn a_long_list_of_changed_files_is_shortened() -> Result<(), Error> {
        let proofs = [proof(1, 'a', DONE, Level::T2, &[])?];
        let changed = paths(&["a", "b", "c", "d", "e"])?;
        let history = Fake::default().with(&sha('a')?, Changes::Files(changed));
        let status = criterion_status(&proofs, &sha('b')?, &history);
        assert_eq!(
            status.owed().as_deref(),
            Some("Changed since the last proof: a, b, c, and 2 more.")
        );
        Ok(())
    }
}
