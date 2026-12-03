//! Proofs that are due to be played again (decision 0007, pull request 14).

mod common;

use std::sync::Arc;

use common::{Failure, Server, TestDb, TestResult, code_of, raw};
use serde_json::{Value, json};
use tramed_core::{
    Actor, CommitSha, CriterionId, Evidence, IntentKind, Level, Moment, ProofProposal, Store,
    Verdict,
};

/// The project's snapshot as the server sends it, and as a client that
/// shares the domain's code reads it.
fn snapshot(
    server: &Server,
    credential: &str,
    project: u64,
) -> Result<(Value, tramed_core::snapshot::Snapshot), Failure> {
    let url = server.url(&format!("/v1/projects/{project}/snapshot"));
    let (status, sent) = raw(Some(credential), "GET", &url, None)?;
    assert_eq!(status, 200, "{sent}");
    let wire: tramed_api::snapshot::Snapshot = serde_json::from_value(sent.clone())?;
    Ok((sent, wire.try_into()?))
}

fn a_project_says_when_its_proofs_are_due_to_be_played_again(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let token = server.token(&ada)?;
    let mut store = server.store(project, &token);
    let claude = Actor::agent("claude")?;
    let intent = store.propose_intent(IntentKind::Feature, "Checkout", "Asked for", &claude)?;
    store.propose_criterion(intent.id(), "Checks out", &claude)?;
    let proof = store.attach_proof(ProofProposal {
        criterion: CriterionId::new(1),
        commit: CommitSha::parse(&"a".repeat(40))?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test {
            name: "checkout_works".into(),
        },
        covers: Vec::new(),
        author: claude,
    })?;
    let later =
        |days: u64| Moment::from_unix_seconds(proof.recorded_at().unix_seconds() + days * 86_400);

    // A new project reminds after thirty days.
    let (sent, read) = snapshot(server, &ada, project)?;
    assert_eq!(sent["play_again_after_days"], 30);
    assert!(read.due(later(29)).is_empty());
    let due = read.due(later(31));
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].criterion, CriterionId::new(1));
    assert_eq!(due[0].tests, ["checkout_works"]);

    // A person signed in changes it; a token does not.
    let setting = server.url(&format!("/v1/projects/{project}/play-again-after"));
    let week = json!({ "days": 7 }).to_string();
    let (status, answer) = raw(Some(&token), "POST", &setting, Some(&week))?;
    assert_eq!(status, 403, "{answer}");
    assert_eq!(code_of(&answer), "needs_session");
    for unreadable in [
        json!({ "days": 0 }),
        json!({ "days": 4000 }),
        json!({ "days": -1 }),
    ] {
        let (status, _) = raw(Some(&ada), "POST", &setting, Some(&unreadable.to_string()))?;
        assert_eq!(status, 400, "{unreadable}");
    }
    let (status, answer) = raw(Some(&ada), "POST", &setting, Some(&week))?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["play_again_after_days"], 7);
    let (sent, read) = snapshot(server, &ada, project)?;
    assert_eq!(sent["play_again_after_days"], 7);
    assert_eq!(read.due(later(8)).len(), 1);
    assert!(read.due(later(6)).is_empty());

    // No reminder at all: the setting is absent, and nothing is ever due.
    for none in [json!({ "days": null }), json!({})] {
        let (status, answer) = raw(Some(&ada), "POST", &setting, Some(&none.to_string()))?;
        assert_eq!(status, 200, "{answer}");
        assert!(answer.get("play_again_after_days").is_none(), "{answer}");
    }
    let (sent, read) = snapshot(server, &ada, project)?;
    assert!(sent.get("play_again_after_days").is_none(), "{sent}");
    assert!(read.due(later(4000)).is_empty());

    // Someone who does not reach the project learns nothing and changes
    // nothing.
    let grace = server.sign_in("grace@example.org")?;
    let (status, _) = raw(Some(&grace), "POST", &setting, Some(&week))?;
    assert_eq!(status, 404);
    Ok(())
}

#[test]
fn a_project_says_when_its_proofs_are_due_to_be_played_again_in_memory() -> TestResult {
    a_project_says_when_its_proofs_are_due_to_be_played_again(&Server::start()?)
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_project_says_when_its_proofs_are_due_to_be_played_again_in_postgres() -> TestResult {
    let db = TestDb::migrated("play_again")?;
    a_project_says_when_its_proofs_are_due_to_be_played_again(&Server::on(Arc::new(
        db.database()?,
    ))?)
}
