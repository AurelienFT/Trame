//! Playing proofs again from the results of a test run (decision 0007).
//!
//! A "Tested" proof names the tests that back it. When the project's tests
//! are run again, somewhere that sees the repository, the results say
//! whether each of those proofs still holds at the commit they ran on. A
//! new proof records it; the old one stays a fact.
//!
//! This module only decides. It records nothing and runs nothing: the
//! project's own CI runs the tests.

use crate::{Basis, Evidence, Proof, criterion_status};

/// What happened to one test in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestOutcome {
    /// It ran and passed.
    Passed,
    /// It ran and failed.
    Failed,
}

/// One test of a run, by the name the test runner gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    /// The runner's name for the test, for example
    /// `store::sqlite::tests::signals_round_trip`.
    pub name: String,
    /// What happened.
    pub outcome: TestOutcome,
}

/// What a test run says about one criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Played {
    /// Every test the proof names ran and passed.
    Passed {
        /// The names, as the proof gives them.
        tests: Vec<String>,
    },
    /// At least one of them failed.
    Failed {
        /// The names, as the proof gives them.
        tests: Vec<String>,
        /// The tests that failed, as the run names them.
        failed: Vec<String>,
    },
    /// None failed, but the run does not contain all of them. Nothing can
    /// be said: the proof was not played.
    NotRun {
        /// The names the run does not contain.
        missing: Vec<String>,
    },
    /// The proof that decides the criterion names no test: a test run
    /// cannot play it. Also when the criterion has no proof.
    NoTestNamed,
}

impl Evidence {
    /// The tests this evidence names, in a form a test run can be matched
    /// against: names separated by commas or line breaks, each without a
    /// space. Anything else in the text is not a name.
    ///
    /// `store::tests::a, store::tests::b` names two tests. `cargo test -p
    /// core: a_test, another` names `another` only: the first part has
    /// spaces, so it reads as a sentence.
    pub fn test_names(&self) -> Vec<&str> {
        let text = match self {
            Self::Test { name } => name,
            Self::FixConfirmed { failing_test } => failing_test,
            Self::Claim { .. } | Self::CodeCitation { .. } | Self::Reproduction { .. } => {
                return Vec::new();
            }
        };
        let mut names: Vec<&str> = Vec::new();
        for part in text.split([',', '\n', ';']) {
            let part = part.trim();
            if !part.is_empty() && !part.contains(char::is_whitespace) && !names.contains(&part) {
                names.push(part);
            }
        }
        names
    }
}

/// Whether the run's test `reported` is the test a proof calls `named`:
/// the same name, or the same name after the runner's own prefix (a crate,
/// a module, a file).
fn is_the_test(reported: &str, named: &str) -> bool {
    match reported.strip_suffix(named) {
        Some("") => true,
        Some(prefix) => prefix.ends_with([':', '.', '/']),
        None => false,
    }
}

/// What `run` says about tests called `names`.
pub fn play(names: &[&str], run: &[TestResult]) -> Played {
    if names.is_empty() {
        return Played::NoTestNamed;
    }
    let tests: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
    let mut failed = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        let mut found = false;
        for result in run.iter().filter(|result| is_the_test(&result.name, name)) {
            found = true;
            if result.outcome == TestOutcome::Failed && !failed.contains(&result.name) {
                failed.push(result.name.clone());
            }
        }
        if !found {
            missing.push((*name).to_owned());
        }
    }
    if !failed.is_empty() {
        Played::Failed { tests, failed }
    } else if !missing.is_empty() {
        Played::NotRun { missing }
    } else {
        Played::Passed { tests }
    }
}

/// What `run` says about the criterion these are the proofs of. The proof
/// that decides the criterion's state is the one played.
pub fn replay(proofs: &[Proof], run: &[TestResult]) -> Played {
    match deciding(proofs) {
        Some(proof) => play(&names_of(proof), run),
        None => Played::NoTestNamed,
    }
}

/// The proof that decides the criterion's state, if it has one.
pub fn deciding(proofs: &[Proof]) -> Option<&Proof> {
    match criterion_status(proofs).basis() {
        Basis::Proof { proof, .. } => proofs.iter().find(|candidate| candidate.id() == *proof),
        Basis::NoProof => None,
    }
}

fn names_of(proof: &Proof) -> Vec<&str> {
    let mut names = Vec::new();
    for name in proof.evidence().iter().flat_map(Evidence::test_names) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Actor, CommitSha, CriterionId, Error, IntentKind, Moment, ProofId, ProofProposal, Verdict,
    };

    fn test(name: &str) -> Evidence {
        Evidence::Test { name: name.into() }
    }

    fn ran(results: &[(&str, TestOutcome)]) -> Vec<TestResult> {
        results
            .iter()
            .map(|(name, outcome)| TestResult {
                name: (*name).to_owned(),
                outcome: *outcome,
            })
            .collect()
    }

    fn proof(id: u64, verdict: Verdict, evidence: Evidence) -> Result<Proof, Error> {
        Proof::accept(
            ProofId::new(id),
            ProofProposal {
                criterion: CriterionId::new(1),
                commit: CommitSha::parse(&"a".repeat(40))?,
                verdict,
                claimed_level: evidence.supports(),
                evidence,
                covers: Vec::new(),
                author: Actor::agent("claude")?,
            },
            IntentKind::Fix,
            Moment::from_unix_seconds(id),
        )
    }

    use TestOutcome::{Failed, Passed};

    #[test]
    fn test_evidence_names_tests_separated_by_commas_or_lines() {
        assert_eq!(test("a::b").test_names(), ["a::b"]);
        assert_eq!(test(" a::b ,c\n d; a::b ").test_names(), ["a::b", "c", "d"]);
        // A sentence is not a name; the names after it are.
        assert_eq!(
            test("cargo test -p core --test x: first_test, second_test").test_names(),
            ["second_test"]
        );
        assert!(
            test("The 28 cases of the suite pass")
                .test_names()
                .is_empty()
        );
        let fix = Evidence::FixConfirmed {
            failing_test: "regression::it_no_longer_panics".into(),
        };
        assert_eq!(fix.test_names(), ["regression::it_no_longer_panics"]);
        let claim = Evidence::Claim {
            note: "a_test".into(),
        };
        assert!(claim.test_names().is_empty());
    }

    #[test]
    fn a_test_is_found_by_its_name_or_by_the_end_of_its_path() {
        let run = ran(&[
            ("core::store::tests::signals_round_trip", Passed),
            ("tests/test_cart.py::test_total", Passed),
            ("com.acme.CartTest.adds", Passed),
        ]);
        for name in [
            "core::store::tests::signals_round_trip",
            "tests::signals_round_trip",
            "signals_round_trip",
            "test_total",
            "CartTest.adds",
        ] {
            assert!(
                matches!(play(&[name], &run), Played::Passed { .. }),
                "{name}"
            );
        }
        // Part of a word is not the test.
        for name in [
            "round_trip",
            "otal",
            "signals_round_trip_twice",
            "Test.adds",
        ] {
            assert!(
                matches!(play(&[name], &run), Played::NotRun { .. }),
                "{name}"
            );
        }
    }

    #[test]
    fn every_named_test_must_have_run_and_passed() {
        let run = ran(&[("m::a", Passed), ("m::b", Failed), ("m::c", Passed)]);
        assert_eq!(
            play(&["a", "c"], &run),
            Played::Passed {
                tests: vec!["a".into(), "c".into()]
            }
        );
        assert_eq!(
            play(&["a", "b"], &run),
            Played::Failed {
                tests: vec!["a".into(), "b".into()],
                failed: vec!["m::b".into()]
            }
        );
        // One that did not run says nothing, even next to ones that passed.
        assert_eq!(
            play(&["a", "z"], &run),
            Played::NotRun {
                missing: vec!["z".into()]
            }
        );
        // But a failure is a failure, whatever else is missing.
        assert!(matches!(play(&["b", "z"], &run), Played::Failed { .. }));
        assert_eq!(play(&[], &run), Played::NoTestNamed);
        assert!(matches!(play(&["a"], &[]), Played::NotRun { .. }));
    }

    #[test]
    fn a_name_shared_by_two_tests_needs_both_to_pass() {
        let run = ran(&[("x::works", Passed), ("y::works", Failed)]);
        assert_eq!(
            play(&["works"], &run),
            Played::Failed {
                tests: vec!["works".into()],
                failed: vec!["y::works".into()]
            }
        );
        assert!(matches!(play(&["x::works"], &run), Played::Passed { .. }));
    }

    #[test]
    fn the_proof_that_decides_is_the_one_played() -> Result<(), Error> {
        let run = ran(&[("m::old", Failed), ("m::new", Passed)]);
        assert_eq!(replay(&[], &run), Played::NoTestNamed);

        let first = proof(1, Verdict::Established, test("old"))?;
        assert!(matches!(
            replay(std::slice::from_ref(&first), &run),
            Played::Failed { .. }
        ));
        // A later proof of the same level decides, and names another test.
        let second = proof(2, Verdict::Established, test("new"))?;
        assert!(matches!(
            replay(&[first.clone(), second], &run),
            Played::Passed { .. }
        ));
        // A proof with no test cannot be played by a test run.
        let explained = proof(
            3,
            Verdict::Established,
            Evidence::CodeCitation {
                location: "src/a.rs:1".into(),
                explanation: "see".into(),
            },
        )?;
        assert_eq!(replay(&[explained], &run), Played::NoTestNamed);
        // A weaker later proof does not hide the tested one.
        let claimed = proof(
            4,
            Verdict::Established,
            Evidence::Claim {
                note: "done".into(),
            },
        )?;
        assert!(matches!(
            replay(&[first, claimed], &run),
            Played::Failed { .. }
        ));
        Ok(())
    }
}
