//! Moving a project that started in a local database to the server.

mod common;

use std::sync::Arc;

use common::{Down, Failure, Server, TestDb, TestResult, code_of, raw};
use serde_json::Value;
use tramed_api::archive::ImportProject;
use tramed_core::store::suite::fill;
use tramed_core::{
    Actor, Approval, Archive, Decision, Intent, IntentId, Moment, Plan, Proof, ProofId, Run,
    Signal, SqliteStore, Store, StoreError,
};
use tramed_server::testing::{in_memory, serve};

/// Long before any test runs, so a date the server set would not match.
const LONG_AGO: Moment = Moment::from_unix_seconds(1_700_000_000);

/// The archive of a local project with one of everything, its proofs
/// dated long ago.
fn local() -> Result<Archive, Failure> {
    let mut store = SqliteStore::open_in_memory()?;
    fill(&mut store)?;
    let mut archive = store.archive()?;
    for proof in &mut archive.proofs {
        proof.recorded_at = LONG_AGO;
    }
    Ok(archive)
}

fn import(
    server: &Server,
    credential: Option<&str>,
    organisation: u64,
    archive: &Archive,
) -> Result<(u16, Value), Failure> {
    let body = serde_json::to_string(&ImportProject {
        name: "Moved".into(),
        archive: archive.clone().into(),
    })?;
    raw(
        credential,
        "POST",
        &server.url(&format!("/v1/organisations/{organisation}/projects/import")),
        Some(&body),
    )
}

/// What a store reads back, for comparing two stores.
#[derive(Debug, PartialEq)]
struct Read {
    signals: Vec<Signal>,
    decisions: Vec<Decision>,
    plans: Vec<Plan>,
    runs: Vec<Run>,
    proofs: Vec<Proof>,
}

fn read(store: &dyn Store) -> Result<(Vec<Intent>, Read), StoreError> {
    let intents = store.intents()?;
    let mut plans = Vec::new();
    let mut proofs = Vec::new();
    for intent in &intents {
        plans.extend(store.plans_for(intent.id())?);
        for criterion in intent.criteria() {
            proofs.extend(store.proofs_for(criterion.id())?);
        }
    }
    let read = Read {
        signals: store.signals()?,
        decisions: store.decisions()?,
        plans,
        runs: store.runs()?,
        proofs,
    };
    Ok((intents, read))
}

fn projects(server: &Server, session: &str, organisation: u64) -> Result<Vec<Value>, Failure> {
    let url = server.url(&format!("/v1/organisations/{organisation}/projects"));
    let (status, answer) = raw(Some(session), "GET", &url, None)?;
    assert_eq!(status, 200, "{answer}");
    Ok(answer.as_array().cloned().unwrap_or_default())
}

fn an_imported_project_holds_what_the_local_one_held(server: &Server) -> TestResult {
    let archive = local()?;
    // What the local database reads once its proofs carry the old date.
    let mut expected = SqliteStore::open_in_memory()?;
    expected.restore(&archive)?;

    let session = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&session, "Engines")?;
    let before = Moment::now();
    let (status, project) = import(server, Some(&session), organisation, &archive)?;
    assert_eq!(status, 200, "{project}");
    assert_eq!(project["name"], "Moved");
    assert_eq!(project["organisation"], organisation);

    // The project says it was moved here, by whom and when.
    assert_eq!(project["imported"]["by"], "ada");
    let at = project["imported"]["at"].as_u64().ok_or("no import date")?;
    assert!(at + 5 >= before.unix_seconds() && at <= before.unix_seconds() + 60);
    let listed = projects(server, &session, organisation)?;
    assert_eq!(listed, std::slice::from_ref(&project));

    let id = project["id"].as_u64().ok_or("no project number")?;
    let mut moved = server.store(id, &session);
    let (intents, facts) = read(&moved)?;
    let (expected_intents, expected_facts) = read(&expected)?;
    // Numbers, authors, texts, and the dates the facts had.
    assert_eq!(facts, expected_facts);
    assert_eq!(moved.proof(ProofId::new(1))?.recorded_at(), LONG_AGO);
    assert_eq!(intents, expected_intents);

    // Approvals are not moved: a person approves again.
    let first = moved.intent(IntentId::new(1))?;
    assert_eq!(first.approval(), &Approval::Pending);
    assert!(
        moved
            .approve_intent(first.id(), &Actor::person("ada")?)?
            .is_approved()
    );

    // Numbers carry on from the ones that came in.
    let next = moved.file_signal("after the move", &Actor::person("ada")?)?;
    assert_eq!(next.id().get(), 3);

    // And the app can read the project.
    let url = server.url(&format!("/v1/projects/{id}/snapshot"));
    let (status, snapshot) = raw(Some(&session), "GET", &url, None)?;
    assert_eq!(status, 200, "{snapshot}");
    assert_eq!(snapshot["intents"].as_array().map(Vec::len), Some(2));
    Ok(())
}

#[test]
fn an_imported_project_holds_what_the_local_one_held_in_memory() -> TestResult {
    an_imported_project_holds_what_the_local_one_held(&Server::start()?)
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn an_imported_project_holds_what_the_local_one_held_in_postgres() -> TestResult {
    let db = TestDb::migrated("import")?;
    an_imported_project_holds_what_the_local_one_held(&Server::on(Arc::new(db.database()?))?)
}

fn an_archive_that_breaks_a_rule_makes_no_project(server: &Server) -> TestResult {
    let good = local()?;
    let session = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&session, "Engines")?;

    let mut cases: Vec<(&str, Archive)> = Vec::new();
    let mut self_raised = good.clone();
    if let Some(proof) = self_raised.proofs.first_mut() {
        let author = proof.author.clone();
        for evidence in &mut proof.evidence {
            evidence.added_by = author.clone();
        }
    }
    cases.push(("a proof raised by its author", self_raised));
    let mut unknown_kind = good.clone();
    if let Some(intent) = unknown_kind.intents.first_mut() {
        intent.kind = "wish".into();
    }
    cases.push(("an unknown kind of intent", unknown_kind));
    let mut no_criterion = good.clone();
    if let Some(proof) = no_criterion.proofs.first_mut() {
        proof.criterion = 99;
    }
    cases.push(("a proof of a criterion that is not there", no_criterion));
    let mut cycle = good.clone();
    if let Some(steps) = cycle.plans.last_mut().map(|plan| &mut plan.steps) {
        let last = steps.last().map(|step| step.id);
        if let (Some(first), Some(last)) = (steps.first_mut(), last) {
            first.depends_on.push(last);
        }
    }
    cases.push(("steps that wait for each other", cycle));
    let mut same_number = good.clone();
    if let Some(signal) = same_number.signals.last_mut() {
        signal.id = 1;
    }
    cases.push(("two signals with one number", same_number));
    let mut odd_event = good.clone();
    if let Some(run) = odd_event.runs.first_mut() {
        run.events.truncate(1);
        if let Some(event) = run.events.first_mut() {
            event.kind = "paused".into();
        }
    }
    cases.push(("an unknown thing that happened to a run", odd_event));

    for (what, archive) in cases {
        assert_ne!(archive, good, "{what}: the case changed nothing");
        let (status, answer) = import(server, Some(&session), organisation, &archive)?;
        assert_eq!(status, 400, "{what}: {answer}");
        assert_eq!(code_of(&answer), "bad_request", "{what}");
        assert!(
            projects(server, &session, organisation)?.is_empty(),
            "{what} left a project behind"
        );
    }

    // The same archive, untouched, is taken.
    let (status, answer) = import(server, Some(&session), organisation, &good)?;
    assert_eq!(status, 200, "{answer}");
    Ok(())
}

#[test]
fn an_archive_that_breaks_a_rule_makes_no_project_in_memory() -> TestResult {
    an_archive_that_breaks_a_rule_makes_no_project(&Server::start()?)
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn an_archive_that_breaks_a_rule_makes_no_project_in_postgres() -> TestResult {
    let db = TestDb::migrated("import_refused")?;
    an_archive_that_breaks_a_rule_makes_no_project(&Server::on(Arc::new(db.database()?))?)
}

#[test]
fn only_a_member_imports_into_an_organisation() -> TestResult {
    let server = Server::start()?;
    let archive = local()?;
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Engines")?;

    let (status, answer) = import(&server, None, organisation, &archive)?;
    assert_eq!(status, 401, "{answer}");

    let grace = server.sign_in("grace@example.org")?;
    let (status, answer) = import(&server, Some(&grace), organisation, &archive)?;
    // As for everything in an organisation: not even that it exists.
    assert_eq!(status, 404, "{answer}");
    assert!(projects(&server, &ada, organisation)?.is_empty());

    // A token imports, as it creates a project: this is what the binary holds.
    let token = server.token(&ada)?;
    let (status, answer) = import(&server, Some(&token), organisation, &archive)?;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["imported"]["by"], "ada");
    Ok(())
}

#[test]
fn a_project_made_the_usual_way_is_not_marked_as_imported() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    server.new_project(&session)?;
    let (status, organisations) = raw(
        Some(&session),
        "GET",
        &server.url("/v1/organisations"),
        None,
    )?;
    assert_eq!(status, 200);
    let organisation = organisations[0]["organisation"]["id"]
        .as_u64()
        .ok_or("no organisation")?;
    let listed = projects(&server, &session, organisation)?;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].get("imported").is_none(), "{}", listed[0]);
    Ok(())
}

#[test]
fn a_storage_failure_is_not_blamed_on_the_archive() -> TestResult {
    let (mut app, outbox) = in_memory()?;
    app.projects = Arc::new(Down);
    let server = Server {
        address: serve(app)?,
        outbox,
    };
    let session = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&session, "Engines")?;

    let (status, answer) = import(&server, Some(&session), organisation, &local()?)?;
    assert_eq!(status, 500, "{answer}");
    assert_eq!(code_of(&answer), "internal");
    assert!(!answer.to_string().contains("hunter2"));
    Ok(())
}
