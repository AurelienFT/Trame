//! The project's CI reports a test run and the proofs are played again
//! (decision 0007, pull request 13).

mod common;

use std::sync::Arc;

use common::{Failure, Server, TestDb, TestResult, code_of, raw};
use serde_json::{Value, json};
use tramed_core::{
    Actor, CommitSha, CriterionId, Evidence, IntentKind, Level, ProofProposal, Store, Verdict,
    criterion_status,
};

fn sha(letter: char) -> String {
    letter.to_string().repeat(40)
}

fn commit(letter: char) -> Result<CommitSha, Failure> {
    Ok(CommitSha::parse(&sha(letter))?)
}

/// What CI sends: the commit, its branch, and each test with whether it
/// passed.
fn run(letter: char, branch: &str, results: &[(&str, bool)]) -> Value {
    let results: Vec<Value> = results
        .iter()
        .map(|(name, passed)| {
            json!({ "name": name, "outcome": if *passed { "passed" } else { "failed" } })
        })
        .collect();
    json!({
        "commit": sha(letter),
        "branch": branch,
        "results": results,
        "by": { "kind": "integration", "name": "ci" }
    })
}

fn report(
    server: &Server,
    credential: &str,
    project: u64,
    run: &Value,
) -> Result<(u16, Value), Failure> {
    raw(
        Some(credential),
        "POST",
        &server.url(&format!("/v1/projects/{project}/test-runs")),
        Some(&run.to_string()),
    )
}

/// The criterion's entry in an answer.
fn played(answer: &Value, criterion: u64) -> Value {
    answer["criteria"]
        .as_array()
        .and_then(|all| all.iter().find(|entry| entry["criterion"] == criterion))
        .cloned()
        .unwrap_or(Value::Null)
}

/// `(verdict, level, commit)` of the criterion as the store derives it,
/// and how many proofs it has.
fn state(
    store: &dyn Store,
    criterion: u64,
) -> Result<(Verdict, Option<Level>, Option<CommitSha>, usize), Failure> {
    let proofs = store.proofs_for(CriterionId::new(criterion))?;
    let status = criterion_status(&proofs);
    Ok((
        status.verdict(),
        status.level(),
        status.played_at().cloned(),
        proofs.len(),
    ))
}

fn a_test_run_on_the_main_branch_plays_the_proofs(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    // The agent's session and CI both hold a token, never a session.
    let token = server.token(&ada)?;
    let mut store = server.store(project, &token);
    let claude = Actor::agent("claude")?;

    let intent = store.propose_intent(IntentKind::Feature, "Checkout", "Asked for", &claude)?;
    for statement in ["Stored", "Explained", "Checks out", "Nothing yet"] {
        store.propose_criterion(intent.id(), statement, &claude)?;
    }
    let attach = |store: &mut dyn Store, criterion: u64, evidence: Evidence| {
        store.attach_proof(ProofProposal {
            criterion: CriterionId::new(criterion),
            commit: commit('a')?,
            verdict: Verdict::Established,
            claimed_level: evidence.supports(),
            evidence,
            covers: Vec::new(),
            author: Actor::agent("claude")?,
        })?;
        Ok::<(), Failure>(())
    };
    attach(
        &mut store,
        1,
        Evidence::Test {
            name: "store::tests::kept, store::tests::read_back".into(),
        },
    )?;
    attach(
        &mut store,
        2,
        Evidence::CodeCitation {
            location: "src/a.rs:1".into(),
            explanation: "see".into(),
        },
    )?;
    attach(
        &mut store,
        3,
        Evidence::Test {
            name: "checkout_works".into(),
        },
    )?;

    // CI runs the tests on main: two pass, one fails.
    let first = run(
        'b',
        "main",
        &[
            ("core::store::tests::kept", true),
            ("core::store::tests::read_back", true),
            ("web::checkout_works", false),
            ("web::unrelated", true),
        ],
    );
    let (status, answer) = report(server, &token, project, &first)?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["decides"], true);
    assert_eq!(answer["main_branch"], "main");
    assert_eq!(answer["without_a_test"], 1);
    assert_eq!(answer["criteria"].as_array().map(Vec::len), Some(2));
    assert_eq!(played(&answer, 1)["outcome"], "passed");
    assert_eq!(played(&answer, 3)["outcome"], "failed");
    assert_eq!(played(&answer, 3)["failed"], json!(["web::checkout_works"]));

    // A new proof at the run's commit, by the integration, for each.
    assert_eq!(
        state(&store, 1)?,
        (Verdict::Established, Some(Level::T2), Some(commit('b')?), 2)
    );
    assert_eq!(
        state(&store, 3)?,
        (Verdict::Broken, Some(Level::T2), Some(commit('b')?), 2)
    );
    let recorded = store.proofs_for(CriterionId::new(1))?;
    assert_eq!(recorded[1].author(), &Actor::integration("ci")?);
    assert_eq!(
        Some(recorded[1].id().get()),
        played(&answer, 1)["proof"].as_u64()
    );
    // The first proof is still there, as it was.
    assert_eq!(recorded[0].commit(), &commit('a')?);
    // What a test run cannot play is left alone.
    assert_eq!(
        state(&store, 2)?,
        (Verdict::Established, Some(Level::T1), Some(commit('a')?), 1)
    );
    assert_eq!(state(&store, 4)?.3, 0);

    // The same run again records nothing more.
    let (_, again) = report(server, &token, project, &first)?;
    assert_eq!(played(&again, 1)["outcome"], "passed");
    assert!(played(&again, 1).get("proof").is_none(), "{again}");
    assert_eq!(state(&store, 1)?.3, 2);
    assert_eq!(state(&store, 3)?.3, 2);

    // The next commit: the fix is in, and one test did not run.
    let second = run(
        'c',
        "main",
        &[
            ("core::store::tests::read_back", true),
            ("web::checkout_works", true),
        ],
    );
    let (_, answer) = report(server, &token, project, &second)?;
    assert_eq!(played(&answer, 3)["outcome"], "passed");
    assert_eq!(
        state(&store, 3)?,
        (Verdict::Established, Some(Level::T2), Some(commit('c')?), 3)
    );
    // Not run is not passed: the proof stays at the commit it was played at.
    assert_eq!(played(&answer, 1)["outcome"], "not_run");
    assert_eq!(played(&answer, 1)["missing"], json!(["store::tests::kept"]));
    assert_eq!(state(&store, 1)?.2, Some(commit('b')?));
    assert_eq!(state(&store, 1)?.3, 2);

    // The new proof names the same tests, so it is played in turn.
    let third = run('d', "main", &[("web::checkout_works", false)]);
    report(server, &token, project, &third)?;
    assert_eq!(state(&store, 3)?.0, Verdict::Broken);
    Ok(())
}

fn a_run_on_another_branch_records_nothing(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let token = server.token(&ada)?;
    let mut store = server.store(project, &token);
    let claude = Actor::agent("claude")?;
    let intent = store.propose_intent(IntentKind::Feature, "Checkout", "Asked for", &claude)?;
    store.propose_criterion(intent.id(), "Checks out", &claude)?;
    store.attach_proof(ProofProposal {
        criterion: CriterionId::new(1),
        commit: commit('a')?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test {
            name: "checkout_works".into(),
        },
        covers: Vec::new(),
        author: claude,
    })?;
    let before = state(&store, 1)?;

    // A pull request breaks the test. Everyone else still sees "Done".
    let broken = [("web::checkout_works", false)];
    let (status, answer) = report(server, &token, project, &run('b', "feat/faster", &broken))?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["decides"], false);
    assert_eq!(answer["main_branch"], "main");
    // It is told what the run would change, and nothing is kept.
    assert_eq!(played(&answer, 1)["outcome"], "failed");
    assert!(played(&answer, 1).get("proof").is_none());
    assert_eq!(state(&store, 1)?, before);

    // Which branch decides is the project's own setting, set by a person.
    let setting = server.url(&format!("/v1/projects/{project}/main-branch"));
    let trunk = json!({ "branch": "trunk" }).to_string();
    let (status, answer) = raw(Some(&token), "POST", &setting, Some(&trunk))?;
    assert_eq!(status, 403, "{answer}");
    assert_eq!(code_of(&answer), "needs_session");
    for unreadable in ["", "  ", "two words"] {
        let body = json!({ "branch": unreadable }).to_string();
        let (status, _) = raw(Some(&ada), "POST", &setting, Some(&body))?;
        assert_eq!(status, 400, "{unreadable:?}");
    }
    let (status, answer) = raw(Some(&ada), "POST", &setting, Some(&trunk))?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["main_branch"], "trunk");

    // From then on `main` is a branch like any other.
    let (_, answer) = report(server, &token, project, &run('b', "main", &broken))?;
    assert_eq!(answer["decides"], false);
    assert_eq!(state(&store, 1)?, before);
    let (_, answer) = report(server, &token, project, &run('b', "trunk", &broken))?;
    assert_eq!(answer["decides"], true);
    assert_eq!(state(&store, 1)?.0, Verdict::Broken);
    Ok(())
}

fn only_someone_who_reaches_the_project_reports(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let token = server.token(&ada)?;
    let good = run('b', "main", &[("a_test", true)]);

    let (status, _) = raw(
        None,
        "POST",
        &server.url(&format!("/v1/projects/{project}/test-runs")),
        Some(&good.to_string()),
    )?;
    assert_eq!(status, 401);
    let grace = server.sign_in("grace@example.org")?;
    let stranger = server.token(&grace)?;
    let (status, answer) = report(server, &stranger, project, &good)?;
    assert_eq!(status, 404, "{answer}");

    // A commit that is not one is refused before anything is recorded.
    let mut bad = good.clone();
    bad["commit"] = json!("abc");
    let (status, answer) = report(server, &token, project, &bad)?;
    assert_eq!(status, 422, "{answer}");
    assert_eq!(code_of(&answer), "invalid_commit_sha");
    // A person signed in reports as themselves, not as a tool.
    let (status, answer) = report(server, &ada, project, &good)?;
    assert_eq!(status, 403, "{answer}");

    // A project with nothing to play says so.
    let (status, answer) = report(server, &token, project, &good)?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["criteria"], json!([]));
    assert_eq!(answer["without_a_test"], 0);
    Ok(())
}

macro_rules! in_memory_and_in_postgres {
    ($($case:ident: $memory:ident, $postgres:ident, $tag:literal;)*) => {$(
        #[test]
        fn $memory() -> TestResult {
            $case(&Server::start()?)
        }

        #[test]
        #[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
        fn $postgres() -> TestResult {
            let db = TestDb::migrated($tag)?;
            $case(&Server::on(Arc::new(db.database()?))?)
        }
    )*};
}

in_memory_and_in_postgres! {
    a_test_run_on_the_main_branch_plays_the_proofs:
        a_test_run_on_the_main_branch_plays_the_proofs_in_memory,
        a_test_run_on_the_main_branch_plays_the_proofs_in_postgres, "runs_main";
    a_run_on_another_branch_records_nothing:
        a_run_on_another_branch_records_nothing_in_memory,
        a_run_on_another_branch_records_nothing_in_postgres, "runs_branch";
    only_someone_who_reaches_the_project_reports:
        only_someone_who_reaches_the_project_reports_in_memory,
        only_someone_who_reaches_the_project_reports_in_postgres, "runs_who";
}
