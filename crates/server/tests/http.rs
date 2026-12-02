//! The API, reached the way the `tramed` binary reaches it.
//!
//! These tests are about the store's rules and the shape of the answers,
//! so the server believes what a caller declares (`common::Trusting`). Who
//! a caller really is, is tested in `tests/accounts.rs`.
//!
//! Most tests serve projects kept in SQLite files, so they run everywhere.
//! The same suite also runs with Postgres behind the server; that test is
//! ignored without one (see `tests/postgres.rs`).

mod common;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tramed_client::HttpStore;
use tramed_core::store::suite;
use tramed_core::{Actor, Error, IntentKind, Store, StoreError};
use tramed_server::postgres::Database;

use common::{ANY_CREDENTIAL, Down, SqliteProjects, TestResult, trusting};

/// Starts a server that believes its callers.
static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
use std::sync::atomic::Ordering;

fn serve(
    projects: Arc<dyn tramed_server::http::Projects>,
) -> Result<String, Box<dyn std::error::Error>> {
    Ok(common::serve(trusting(projects))?)
}

/// One project on a running server, opened afresh by each reader.
struct OverHttp {
    server: String,
    project: u64,
}

impl OverHttp {
    fn new(server: &str) -> Result<Self, StoreError> {
        Ok(Self {
            server: server.to_owned(),
            // A caller that is believed needs no organisation of its own.
            // No two projects of an organisation share a name.
            project: HttpStore::create_project(
                server,
                ANY_CREDENTIAL,
                1,
                &format!("suite {}", NEXT.fetch_add(1, Ordering::Relaxed)),
            )?,
        })
    }

    fn store(&self) -> HttpStore {
        HttpStore::new(&self.server, self.project).signed_in(ANY_CREDENTIAL)
    }
}

impl suite::Project for OverHttp {
    fn open(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(self.store()))
    }
}

/// Sends a request no well-behaved client would, and returns the status
/// and the JSON body.
fn raw(
    method: &str,
    url: &str,
    body: Option<&str>,
) -> Result<(u16, Value), Box<dyn std::error::Error>> {
    common::raw(Some(ANY_CREDENTIAL), method, url, body)
}

// --- The contract every store keeps ----------------------------------------

#[test]
fn the_store_suite_passes_over_http() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let passed = suite::run(|| OverHttp::new(&server))?;
    assert_eq!(passed, suite::CASES.len());
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn the_store_suite_passes_over_http_with_postgres_behind() -> TestResult {
    let admin_url = std::env::var("TRAMED_TEST_POSTGRES_URL")
        .map_err(|_| "set TRAMED_TEST_POSTGRES_URL to run the Postgres tests")?;
    let Some((base, _)) = admin_url.rsplit_once('/') else {
        return Err("TRAMED_TEST_POSTGRES_URL must end with a database name".into());
    };
    let name = format!("tramed_test_http_{}", std::process::id());
    let mut admin = postgres::Client::connect(&admin_url, postgres::NoTls)?;
    admin.batch_execute(&format!("CREATE DATABASE {name}"))?;

    let outcome = (|| -> Result<usize, Box<dyn std::error::Error>> {
        let database = Database::at(&format!("{base}/{name}"))?;
        database.migrate()?;
        // The suite's projects go in organisation 1, which Postgres wants
        // to exist.
        tramed_server::organisations::Organisations::create(
            &database,
            "suite",
            "suite",
            "suite@example.org",
        )?;
        let server = serve(Arc::new(database))?;
        Ok(suite::run(|| OverHttp::new(&server))?)
    })();
    let _ = admin.batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)"));
    assert_eq!(outcome?, suite::CASES.len());
    Ok(())
}

// --- What a client gets back -------------------------------------------------

#[test]
fn a_refusal_comes_back_as_the_error_the_local_store_gives() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let project = OverHttp::new(&server)?;
    let mut store = project.store();
    let agent = Actor::agent("claude")?;
    let intent = store.propose_intent(IntentKind::Feature, "t", "r", &agent)?;
    store.propose_criterion(intent.id(), "c", &agent)?;

    let by_agent = store.approve_intent(intent.id(), &agent);
    assert!(matches!(
        by_agent,
        Err(StoreError::Rule(Error::NotAPerson {
            action: "approve an intent"
        }))
    ));
    // The server said no; it is not the client that stopped the request.
    assert!(!store.intent(intent.id())?.is_approved());
    Ok(())
}

#[test]
fn an_unknown_project_is_not_found() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let missing = HttpStore::new(&server, 41)
        .signed_in(ANY_CREDENTIAL)
        .signals();
    assert!(matches!(
        missing,
        Err(StoreError::NotFound {
            what: "project",
            id: 41
        })
    ));
    Ok(())
}

#[test]
fn two_projects_on_one_server_do_not_see_each_other() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let (first, second) = (OverHttp::new(&server)?, OverHttp::new(&server)?);
    assert_ne!(first.project, second.project);
    first
        .store()
        .file_signal("only here", &Actor::person("Ada")?)?;
    assert_eq!(first.store().signals()?.len(), 1);
    assert!(second.store().signals()?.is_empty());
    Ok(())
}

#[test]
fn a_session_name_with_odd_characters_is_found_again() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let mut store = OverHttp::new(&server)?.store();
    let session = "a b&c=d/é?#";
    let run = store.start_run(&Actor::agent("claude")?, None, Some(session))?;
    assert_eq!(store.run_for_session(session)?, Some(run));
    assert_eq!(store.run_for_session("another")?, None);
    Ok(())
}

#[test]
fn a_server_that_cannot_be_reached_is_an_error_not_a_hang() -> TestResult {
    // A port nothing listens on: bound, then released.
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let store = HttpStore::with_timeout(
        &format!("http://127.0.0.1:{port}"),
        1,
        Duration::from_secs(2),
    );
    let started = Instant::now();
    let outcome = store.signals();
    let Err(StoreError::Backend(detail)) = outcome else {
        return Err("an unreachable server did not give a backend error".into());
    };
    assert!(
        detail.to_string().contains("could not be reached"),
        "{detail}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    Ok(())
}

// --- What the server answers to anything -------------------------------------

#[test]
fn a_request_that_cannot_be_read_gets_a_refusal_in_json() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let project = OverHttp::new(&server)?.project;
    let signals = format!("{server}/v1/projects/{project}/signals");

    let (status, body) = raw("POST", &signals, Some("{not json"))?;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");

    let (status, body) = raw("POST", &signals, Some(r#"{"summary":"no source"}"#))?;
    assert_eq!(
        (status, &body["error"]["code"]),
        (400, &json!("bad_request"))
    );

    let unknown_kind = r#"{"summary":"s","source":{"kind":"robot","name":"x"}}"#;
    let (status, body) = raw("POST", &signals, Some(unknown_kind))?;
    assert_eq!(
        (status, &body["error"]["code"]),
        (400, &json!("bad_request"))
    );

    let (status, body) = raw("GET", &format!("{server}/v1/projects/abc/signals"), None)?;
    assert_eq!(
        (status, &body["error"]["code"]),
        (400, &json!("bad_request"))
    );

    let (status, body) = raw("GET", &format!("{server}/nowhere"), None)?;
    assert_eq!(
        (status, &body["error"]["code"]),
        (404, &json!("bad_request"))
    );

    let (status, body) = raw(
        "GET",
        &format!("{server}/v1/projects/{project}/session-run"),
        None,
    )?;
    assert_eq!(
        (status, &body["error"]["code"]),
        (400, &json!("bad_request"))
    );
    Ok(())
}

#[test]
fn a_refused_write_gets_the_rule_and_its_sentence() -> TestResult {
    let server = serve(Arc::new(SqliteProjects::new()?))?;
    let project = OverHttp::new(&server)?.project;
    let signals = format!("{server}/v1/projects/{project}/signals");

    let empty = r#"{"summary":"  ","source":{"kind":"person","name":"Ada"}}"#;
    let (status, body) = raw("POST", &signals, Some(empty))?;
    assert_eq!(status, 422);
    assert_eq!(
        body,
        json!({
            "error": { "code": "empty_field", "field": "summary" },
            "message": "`summary` must not be empty"
        })
    );

    // An actor without a name is refused like any other empty field.
    let nameless = r#"{"summary":"s","source":{"kind":"person","name":""}}"#;
    let (status, body) = raw("POST", &signals, Some(nameless))?;
    assert_eq!(status, 422);
    assert_eq!(
        body["error"],
        json!({ "code": "empty_field", "field": "actor name" })
    );

    let (status, body) = raw(
        "GET",
        &format!("{server}/v1/projects/{project}/intents/9"),
        None,
    )?;
    assert_eq!(status, 404);
    assert_eq!(
        body["error"],
        json!({ "code": "not_found", "what": "intent", "id": 9 })
    );
    Ok(())
}

#[test]
fn what_went_wrong_inside_the_server_is_not_told_to_the_caller() -> TestResult {
    let server = serve(Arc::new(Down))?;
    for (method, url) in [
        ("GET", format!("{server}/v1/organisations/1/projects")),
        ("GET", format!("{server}/v1/projects/1/signals")),
    ] {
        let (status, body) = raw(method, &url, None)?;
        assert_eq!(status, 500);
        assert_eq!(body["error"]["code"], "internal");
        assert!(!body.to_string().contains("hunter2"), "{body}");
    }
    let Err(StoreError::Backend(detail)) = HttpStore::new(&server, 1)
        .signed_in(ANY_CREDENTIAL)
        .signals()
    else {
        return Err("a failing server did not give a backend error".into());
    };
    assert!(!detail.to_string().contains("hunter2"));
    Ok(())
}
