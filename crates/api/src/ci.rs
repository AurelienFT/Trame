//! A test run reported by the project's CI, and what it played
//! (decision 0007, pull request 13).
//!
//! The project's own CI runs the tests. It then tells the server which
//! passed and failed at which commit. For each criterion whose deciding
//! proof names tests of that run, the server records a new proof: "Done ·
//! Tested" at that commit, or "Broken".
//!
//! Only a run on the project's main branch records anything. A run on
//! another branch gets the same answer, to show what it would change, and
//! nothing is kept: a failing pull request does not mark a criterion
//! "Broken" for everyone.

use serde::{Deserialize, Serialize};

use crate::Actor;

/// What happened to one test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    /// It ran and passed.
    Passed,
    /// It ran and failed.
    Failed,
}

/// One test of a run. A test that was skipped is left out: it did not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestResult {
    /// The test runner's name for it.
    pub name: String,
    /// What happened.
    pub outcome: TestOutcome,
}

/// Reports a test run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestRun {
    /// The full commit the tests ran on.
    pub commit: String,
    /// The branch that commit is on.
    pub branch: String,
    /// The tests that ran.
    pub results: Vec<TestResult>,
    /// What reports: an integration, by its name (`ci`).
    pub by: Actor,
}

/// What a test run says about one criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayedOutcome {
    /// Every test its proof names ran and passed.
    Passed,
    /// At least one failed.
    Failed,
    /// The run does not contain all of them: the proof was not played.
    NotRun,
}

/// One criterion whose deciding proof names tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionPlayed {
    /// The intent it belongs to.
    pub intent: u64,
    /// The criterion.
    pub criterion: u64,
    /// What the run says about it.
    pub outcome: PlayedOutcome,
    /// The tests that failed, as the run names them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    /// The tests its proof names that the run does not contain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// The proof recorded for it. Absent when the run does not decide,
    /// when the proof was not played, or when this run was already
    /// recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<u64>,
}

/// What a reported test run did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replayed {
    /// Whether the run was on the project's main branch. Otherwise nothing
    /// was recorded, and `criteria` says what would have been.
    pub decides: bool,
    /// The project's main branch.
    pub main_branch: String,
    /// The criteria whose deciding proof names tests.
    pub criteria: Vec<CriterionPlayed>,
    /// How many criteria have a deciding proof that names no test: a test
    /// run cannot play those.
    pub without_a_test: u64,
}

/// Says after how many days a proof behind a "Done" is due to be played
/// again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayAgainAfter {
    /// The number of days, at least one. Absent or `null`: no reminder.
    #[serde(default)]
    pub days: Option<u32>,
}

/// Says which branch decides the state of the project's criteria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainBranch {
    /// The branch's name.
    pub branch: String,
}
