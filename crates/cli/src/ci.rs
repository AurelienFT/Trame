//! `tramed ci report`: tells the server which tests passed and failed at a
//! commit, so that the proofs that name them are played again (decision
//! 0011).
//!
//! Tramed runs no test. The project's CI does, as it already did, and
//! hands over what its test tool wrote: JUnit XML, which nearly every tool
//! can write, or the text `cargo test` prints.

use std::path::{Path, PathBuf};

use tramed_api::ci::{PlayedOutcome, Replayed, TestOutcome, TestResult, TestRun};
use tramed_api::{Actor, ActorKind};
use tramed_client::Server;

use crate::error::CliError;
use crate::git::Git;
use crate::{config, credentials, project};

/// What `tramed ci report` was asked.
#[derive(Debug, Default)]
pub struct Report {
    /// JUnit XML files.
    pub junit: Vec<PathBuf>,
    /// Files holding the output of `cargo test`.
    pub cargo_test: Vec<PathBuf>,
    /// The commit the tests ran on. The one checked out when not given.
    pub commit: Option<String>,
    /// The branch that commit is on. Read from CI's environment or from
    /// git when not given.
    pub branch: Option<String>,
}

/// The tests of a `cargo test` run, from what it printed.
///
/// One line per test: `test store::tests::kept ... ok`. A test that was
/// ignored did not run and is left out. So is a line cut in two by
/// something the test itself printed, which only happens with
/// `--nocapture`.
pub fn from_cargo_test(output: &str) -> Vec<TestResult> {
    let mut results = Vec::new();
    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("test ") else {
            continue;
        };
        let Some((name, outcome)) = rest.rsplit_once(" ... ") else {
            continue;
        };
        // `ok`, or `ok <0.01s>` when timings are on.
        let outcome = match outcome.split_whitespace().next() {
            Some("ok") => TestOutcome::Passed,
            Some("FAILED") => TestOutcome::Failed,
            _ => continue,
        };
        let name = name.strip_suffix(" - should panic").unwrap_or(name).trim();
        results.push(TestResult {
            name: name.to_owned(),
            outcome,
        });
    }
    results
}

/// The tests of a JUnit XML report.
///
/// Each `<testcase>` is a test, named `<classname>.<name>`. It failed if it
/// holds a `<failure>` or an `<error>`, did not run if it holds a
/// `<skipped>`, and passed otherwise. Everything else in the file is not
/// read.
pub fn from_junit(xml: &str) -> Vec<TestResult> {
    let xml = without_comments_and_cdata(xml);
    let mut results = Vec::new();
    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<testcase") {
        let after = &rest[start + "<testcase".len()..];
        // `<testcases>` is another element.
        if !after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            rest = after;
            continue;
        }
        let Some(tag_end) = end_of_tag(after) else {
            break;
        };
        let tag = &after[..tag_end];
        let self_closed = tag.ends_with('/');
        let (body, next) = if self_closed {
            ("", &after[tag_end + 1..])
        } else {
            let inside = &after[tag_end + 1..];
            match inside.find("</testcase") {
                Some(close) => (&inside[..close], &inside[close..]),
                None => (inside, ""),
            }
        };
        rest = next;

        let Some(name) = attribute(tag, "name") else {
            continue;
        };
        let name = match attribute(tag, "classname") {
            Some(class) if !class.is_empty() => format!("{class}.{name}"),
            _ => name,
        };
        let outcome = if holds(body, "failure") || holds(body, "error") {
            TestOutcome::Failed
        } else if holds(body, "skipped") {
            continue;
        } else {
            TestOutcome::Passed
        };
        results.push(TestResult { name, outcome });
    }
    results
}

/// The text with every comment and CDATA section removed: what a test
/// printed must not be read as part of the report.
fn without_comments_and_cdata(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    loop {
        let comment = rest.find("<!--").map(|at| (at, "-->"));
        let cdata = rest.find("<![CDATA[").map(|at| (at, "]]>"));
        let next = match (comment, cdata) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (one, other) => one.or(other),
        };
        let Some((at, close)) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        match rest[at..].find(close) {
            Some(end) => rest = &rest[at + end + close.len()..],
            None => return out,
        }
    }
}

/// Where the tag that starts `text` ends: its `>`, outside any quoted
/// value.
fn end_of_tag(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, character) in text.char_indices() {
        match (quote, character) {
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), _) if character == open => quote = None,
            (None, '>') => return Some(at),
            _ => {}
        }
    }
    None
}

/// The value of an attribute of a tag, with XML's five entities read.
fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let equals = rest.find('=')?;
        let name = rest[..equals].trim();
        let value = rest[equals + 1..].trim_start();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let close = value[1..].find(quote)?;
        if name == wanted {
            return Some(unescaped(&value[1..=close]));
        }
        rest = &value[close + 2..];
    }
}

fn unescaped(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Whether `body` holds an element called `element`.
fn holds(body: &str, element: &str) -> bool {
    let open = format!("<{element}");
    body.match_indices(&open).any(|(at, _)| {
        body[at + open.len()..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
    })
}

fn read(path: &Path) -> Result<String, CliError> {
    std::fs::read_to_string(path).map_err(|source| CliError::Io {
        path: path.to_owned(),
        source,
    })
}

/// The branch the tests ran on. CI checks a commit out without its branch,
/// so its own description comes first: on GitHub Actions the branch of a
/// pull request, else the branch that was pushed.
fn branch(given: Option<String>, git: &Git) -> Result<String, CliError> {
    let named = given.into_iter().chain(
        ["GITHUB_HEAD_REF", "GITHUB_REF_NAME"]
            .into_iter()
            .filter_map(|variable| std::env::var(variable).ok()),
    );
    for name in named {
        let name = name.trim();
        if !name.is_empty() {
            return Ok(name.to_owned());
        }
    }
    git.branch()?.ok_or_else(|| {
        CliError::Connect(
            "which branch the tests ran on is not known: no branch is checked out. Say it \
             with `--branch <name>`."
                .to_owned(),
        )
    })
}

/// Reads the results, reports them, and returns what to tell the person.
pub fn report(start: &Path, asked: Report) -> Result<String, CliError> {
    if asked.junit.is_empty() && asked.cargo_test.is_empty() {
        return Err(CliError::Connect(
            "give the test results: `--junit <file>` for JUnit XML, or `--cargo-test <file>` \
             for what `cargo test` printed."
                .to_owned(),
        ));
    }
    let root = project::find_root(start)?;
    let Some(link) = config::link(&root)? else {
        return Err(CliError::Connect(format!(
            "this repository is not connected to a server, so there is nowhere to report \
             to. Connect it with `tramed init --server <address>` and commit {}.",
            config::FILE
        )));
    };
    let token = credentials::token_for(&link.url)?.ok_or_else(|| CliError::NotSignedIn {
        server: credentials::address(&link.url),
    })?;

    let mut results = Vec::new();
    for path in &asked.junit {
        results.extend(from_junit(&read(path)?));
    }
    for path in &asked.cargo_test {
        results.extend(from_cargo_test(&read(path)?));
    }
    if results.is_empty() {
        return Err(CliError::Connect(
            "no test was found in the results given, so nothing was reported. Check that \
             the files are what the test tool wrote."
                .to_owned(),
        ));
    }

    let git = Git::new(&root);
    let commit = match asked.commit {
        Some(commit) => commit.trim().to_owned(),
        None => git
            .head()?
            .ok_or_else(|| CliError::Git("this repository has no commit yet".to_owned()))?
            .as_str()
            .to_owned(),
    };
    let branch = branch(asked.branch, &git)?;
    let tests = results.len();
    let run = TestRun {
        commit: commit.clone(),
        branch: branch.clone(),
        results,
        by: Actor {
            kind: ActorKind::Integration,
            name: "ci".to_owned(),
        },
    };
    let replayed = Server::at(&link.url).report_test_run(&token, link.project, &run)?;
    Ok(said(&replayed, tests, &commit, &branch))
}

/// What a reported run did, in plain words.
pub fn said(replayed: &Replayed, tests: usize, commit: &str, branch: &str) -> String {
    let short: String = commit.chars().take(7).collect();
    let mut text = format!("Reported {tests} tests at {short} on {branch}.\n");
    if replayed.decides {
        text.push_str("Proofs played again:\n");
    } else {
        text.push_str(&format!(
            "Only {} decides the state of this project's criteria: nothing was recorded.\n\
             On {} this run would give:\n",
            replayed.main_branch, replayed.main_branch
        ));
    }
    if replayed.criteria.is_empty() {
        text.push_str("  none: no criterion has a proof that names a test.\n");
    }
    for played in &replayed.criteria {
        let what = match played.outcome {
            PlayedOutcome::Passed => "Done · Tested".to_owned(),
            PlayedOutcome::Failed => format!("Broken: {} failed", played.failed.join(", ")),
            PlayedOutcome::NotRun => {
                format!("Not played: {} did not run", played.missing.join(", "))
            }
        };
        text.push_str(&format!(
            "  intent {}, criterion {}  {what}\n",
            played.intent, played.criterion
        ));
    }
    if replayed.without_a_test > 0 {
        text.push_str(&format!(
            "{} criteria have a proof that names no test: a test run cannot play them.\n",
            replayed.without_a_test
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use tramed_api::ci::CriterionPlayed;

    fn names(results: &[TestResult]) -> Vec<(&str, bool)> {
        results
            .iter()
            .map(|r| (r.name.as_str(), r.outcome == TestOutcome::Passed))
            .collect()
    }

    #[test]
    fn cargo_test_output_gives_each_test_that_ran() {
        let output = "
   Compiling tramed-core v0.0.0
     Running unittests src/lib.rs (target/debug/deps/tramed_core-0f)

running 5 tests
test store::tests::kept ... ok
test store::tests::read_back ... FAILED
test store::tests::slow ... ignored, needs Postgres
test store::tests::refuses - should panic ... ok
test store::tests::timed ... ok <0.012s>

failures:

---- store::tests::read_back stdout ----
thread 'store::tests::read_back' panicked at src/lib.rs:3:5:
test result: FAILED. 3 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out

   Doc-tests tramed_core
test src/lib.rs - plain (line 12) ... ok
";
        assert_eq!(
            names(&from_cargo_test(output)),
            [
                ("store::tests::kept", true),
                ("store::tests::read_back", false),
                ("store::tests::refuses", true),
                ("store::tests::timed", true),
                ("src/lib.rs - plain (line 12)", true),
            ]
        );
        assert!(from_cargo_test("nothing here\ntest result: ok.").is_empty());
    }

    #[test]
    fn junit_xml_gives_each_test_that_ran() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="run" tests="6">
  <!-- <testcase name="in_a_comment"/> -->
  <testsuite name="cart" tests="6">
    <testcase classname="tests.test_cart" name="test_total" time="0.01"/>
    <testcase name="test_empty" classname="tests.test_cart" time="0.01"></testcase>
    <testcase classname="tests.test_cart" name="test_tax">
      <failure message="expected 3 &gt; 2" type="AssertionError">trace</failure>
    </testcase>
    <testcase classname='tests.test_cart' name='test_crash'><error message="boom"/></testcase>
    <testcase classname="tests.test_cart" name="test_later"><skipped/></testcase>
    <testcase classname="tests.test_cart" name="a &lt;b&gt; &amp; &quot;c&quot;">
      <system-out><![CDATA[printed <testcase name="not_one"/> and <failure/>]]></system-out>
    </testcase>
    <testcase name="no_class"/>
  </testsuite>
</testsuites>"#;
        assert_eq!(
            names(&from_junit(xml)),
            [
                ("tests.test_cart.test_total", true),
                ("tests.test_cart.test_empty", true),
                ("tests.test_cart.test_tax", false),
                ("tests.test_cart.test_crash", false),
                ("tests.test_cart.a <b> & \"c\"", true),
                ("no_class", true),
            ]
        );
        assert!(from_junit("<testsuites></testsuites>").is_empty());
        assert!(from_junit("not xml at all").is_empty());
        // A file cut short does not panic and keeps what is whole.
        let cut = r#"<testsuite><testcase name="whole"/><testcase name="cu"#;
        assert_eq!(names(&from_junit(cut)), [("whole", true)]);
    }

    fn played(criterion: u64, outcome: PlayedOutcome) -> CriterionPlayed {
        CriterionPlayed {
            intent: 2,
            criterion,
            outcome,
            failed: Vec::new(),
            missing: Vec::new(),
            proof: None,
        }
    }

    #[test]
    fn what_is_said_tells_what_was_played_and_what_was_not() {
        let mut broken = played(3, PlayedOutcome::Failed);
        broken.failed = vec!["web::checkout_works".into()];
        let mut missing = played(5, PlayedOutcome::NotRun);
        missing.missing = vec!["store::tests::kept".into()];
        let mut replayed = Replayed {
            decides: true,
            main_branch: "main".into(),
            criteria: vec![played(1, PlayedOutcome::Passed), broken, missing],
            without_a_test: 2,
        };
        assert_eq!(
            said(&replayed, 412, &"56bd9fd0".repeat(5), "main"),
            "Reported 412 tests at 56bd9fd on main.\n\
             Proofs played again:\n  \
             intent 2, criterion 1  Done · Tested\n  \
             intent 2, criterion 3  Broken: web::checkout_works failed\n  \
             intent 2, criterion 5  Not played: store::tests::kept did not run\n\
             2 criteria have a proof that names no test: a test run cannot play them.\n"
        );

        replayed.decides = false;
        let elsewhere = said(&replayed, 412, &"56bd9fd0".repeat(5), "feat/faster");
        assert!(
            elsewhere.contains(
                "Only main decides the state of this project's criteria: nothing was recorded."
            ),
            "{elsewhere}"
        );
        assert!(
            elsewhere.contains("On main this run would give:"),
            "{elsewhere}"
        );

        replayed.criteria.clear();
        replayed.without_a_test = 0;
        assert!(said(&replayed, 1, "abc", "main").contains("no criterion has a proof"));
    }
}
