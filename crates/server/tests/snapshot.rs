//! The whole project in one answer: `GET /v1/projects/{id}/snapshot`.
//!
//! The journey is run with everything in memory and with everything in
//! Postgres (ignored without one, see `tests/postgres.rs`).

mod common;

use std::sync::Arc;

use serde_json::Value;
use tramed_core::snapshot::{RunState, Snapshot};
use tramed_core::{
    Actor, CommitSha, Evidence, IntentKind, Level, ProofProposal, RepoPath, StepDraft, Store,
    Verdict, criterion_status,
};

use common::{Failure, Server, TestDb, TestResult, raw};

fn get(server: &Server, credential: Option<&str>, path: &str) -> Result<(u16, Value), Failure> {
    raw(credential, "GET", &server.url(path), None)
}

/// A person and their agent fill a project; the snapshot the server answers
/// with is what any client would work out from the same facts.
fn the_snapshot_is_what_the_store_holds_and_what_a_client_derives(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Analytical Engines")?;
    let project =
        tramed_client::HttpStore::create_project(&server.address, &ada, organisation, "engine")?;
    let path = format!("/v1/projects/{project}/snapshot");

    // An empty project has a snapshot too: it needs no repository.
    let (status, empty) = get(server, Some(&ada), &path)?;
    assert_eq!(status, 200, "{empty}");
    assert_eq!(empty["name"], "engine");
    assert_eq!(empty["intents"], serde_json::json!([]));

    // Ada writes an intent in her session; her agent works with a token.
    let mut hers = server.store(project, &ada);
    let me = Actor::person("whoever")?;
    let intent = hers.propose_intent(
        IntentKind::Feature,
        "Guest checkout",
        "Fewer drop-offs",
        &me,
    )?;
    hers.propose_criterion(intent.id(), "A guest order creates no account", &me)?;
    let intent = hers.propose_criterion(intent.id(), "The guest gets a receipt", &me)?;
    hers.approve_intent(intent.id(), &me)?;
    let (proved, unproved) = (intent.criteria()[0].id(), intent.criteria()[1].id());

    let token = server.token(&ada)?;
    let mut agents = server.store(project, &token);
    let claude = Actor::agent("claude")?;
    let step = |title: &str| StepDraft {
        title: title.to_owned(),
        depends_on: Vec::new(),
    };
    let plan = agents.write_plan(intent.id(), &claude, &[step("Order"), step("Receipt")])?;
    let run = agents.start_run(&claude, Some("feat/guest"), Some("session-1"))?;
    let proof = agents.attach_proof(ProofProposal {
        criterion: proved,
        commit: CommitSha::parse(&"a".repeat(40))?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test {
            name: "guest_order_creates_no_account".into(),
        },
        covers: vec![RepoPath::parse("src/checkout")?],
        author: claude.clone(),
    })?;
    agents.file_signal("The receipt template is missing", &claude)?;
    agents.record_decision(
        "Receipts",
        "By email",
        "No account to show them in",
        &claude,
    )?;

    let (status, answer) = get(server, Some(&ada), &path)?;
    assert_eq!(status, 200, "{answer}");

    // The states are in the answer, for a client that does not share the
    // domain's code: verdict, level, and the commit and date of the proof.
    assert_eq!(
        answer["criteria"],
        serde_json::json!([
            {
                "criterion": proved.get(),
                "verdict": "established",
                "level": "T2",
                "decided_by": {
                    "proof": proof.id().get(),
                    "commit": "a".repeat(40),
                    "recorded_at": proof.recorded_at().unix_seconds()
                }
            },
            { "criterion": unproved.get(), "verdict": "owed", "level": null, "decided_by": null }
        ])
    );

    // What nothing records is not in the answer at all, not even empty.
    for absent in [
        "proposals",
        "assumptions",
        "origin",
        "zone",
        "delivery",
        "activity",
    ] {
        assert!(
            !answer.to_string().contains(&format!("\"{absent}\"")),
            "`{absent}` is not recorded and must not be sent: {answer}"
        );
    }

    // A client rebuilds the domain's snapshot from the answer. It is the
    // one built from the store directly, which is what the binary reads.
    let wire: tramed_api::snapshot::Snapshot = serde_json::from_value(answer.clone())?;
    let snapshot = Snapshot::try_from(wire)?;
    // The store holds the facts; the server adds the project's settings,
    // which a store does not hold.
    let mut from_the_store = Snapshot::from_store("engine", &hers)?;
    assert_eq!(from_the_store.project.play_again_after_days, None);
    from_the_store.project.play_again_after_days = Some(30);
    assert_eq!(snapshot, from_the_store);

    assert_eq!(snapshot.project.name, "engine");
    assert_eq!(snapshot.intents[0].plan.as_ref(), Some(&plan));
    assert!(snapshot.intents[0].intent.is_approved());
    assert_eq!(snapshot.proofs, std::slice::from_ref(&proof));
    assert_eq!(snapshot.runs[0].run, run);
    assert_eq!(snapshot.runs[0].state, RunState::Running);
    assert_eq!(snapshot.project.agents_connected, 1);
    assert_eq!(snapshot.signals.len(), 1);
    assert_eq!(snapshot.decisions.len(), 1);
    assert_eq!(snapshot.proposals, None);

    // And the state of each criterion is the one the binary prints.
    for criterion in [proved, unproved] {
        assert_eq!(
            snapshot.status(criterion),
            criterion_status(&agents.proofs_for(criterion)?)
        );
    }

    // The agent's token reads the same snapshot.
    assert_eq!(get(server, Some(&token), &path)?, (200, answer));

    // The run ends: the next snapshot says so.
    agents.end_run(run.id(), "session ended")?;
    let (_, later) = get(server, Some(&ada), &path)?;
    let later = Snapshot::try_from(serde_json::from_value::<tramed_api::snapshot::Snapshot>(
        later,
    )?)?;
    assert_eq!(later.runs[0].state, RunState::Finished);
    assert_eq!(later.project.agents_connected, 0);

    // Someone who is not a member learns nothing, not even that the
    // project exists; and without a credential nothing is answered.
    let lin = server.sign_in("lin@example.org")?;
    let (status, refused) = get(server, Some(&lin), &path)?;
    let nowhere = format!("/v1/projects/{}/snapshot", project + 1000);
    let (_, missing) = get(server, Some(&lin), &nowhere)?;
    assert_eq!(status, 404);
    assert_eq!(refused["error"]["code"], "not_found");
    assert_eq!(
        refused["message"]
            .as_str()
            .map(|m| m.replace(&project.to_string(), "N")),
        missing["message"]
            .as_str()
            .map(|m| m.replace(&(project + 1000).to_string(), "N"))
    );
    let (status, _) = get(server, None, &path)?;
    assert_eq!(status, 401);
    Ok(())
}

#[test]
fn the_snapshot_is_what_the_store_holds_and_what_a_client_derives_in_memory() -> TestResult {
    the_snapshot_is_what_the_store_holds_and_what_a_client_derives(&Server::start()?)
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn the_snapshot_is_what_the_store_holds_and_what_a_client_derives_in_postgres() -> TestResult {
    let db = TestDb::migrated("snapshot")?;
    the_snapshot_is_what_the_store_holds_and_what_a_client_derives(&Server::on(Arc::new(
        db.database()?,
    ))?)
}
