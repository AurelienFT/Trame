//! Who a caller is, and what that lets it do.
//!
//! These tests go through the API the way a client does: they sign in with
//! the code a person would have received, and send the secrets they were
//! given. Accounts are kept in memory, so the tests run everywhere; the
//! last ones run the same journey on Postgres and are ignored without one
//! (see `tests/postgres.rs`).

mod common;

use std::sync::Arc;

use serde_json::{Value, json};
use trame_client::HttpStore;
use trame_core::{
    Actor, Approval, CommitSha, Evidence, IntentKind, Level, ProofProposal, Store, StoreError,
    Verdict,
};
use trame_server::accounts::{Accounts, Caller, Digest};
use trame_server::http::App;
use trame_server::postgres::Database;

use common::{InMemory, Outbox, SqliteProjects, TestResult, raw};

type Failure = Box<dyn std::error::Error>;

/// A running server and the codes it "sent".
struct Server {
    address: String,
    outbox: Arc<Outbox>,
}

impl Server {
    fn start() -> Result<Self, Failure> {
        Self::with(Arc::new(InMemory::default()))
    }

    fn with(accounts: Arc<dyn Accounts>) -> Result<Self, Failure> {
        let outbox = Arc::new(Outbox::default());
        let address = common::serve(App {
            projects: Arc::new(SqliteProjects::new()?),
            accounts,
            mailer: outbox.clone(),
        })?;
        Ok(Self { address, outbox })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    /// Signs `email` in the way a person does and returns the session's
    /// secret.
    fn sign_in(&self, email: &str) -> Result<String, Failure> {
        let body = json!({ "email": email }).to_string();
        let (status, answer) = raw(None, "POST", &self.url("/v1/sign-in"), Some(&body))?;
        if status != 200 {
            return Err(format!("asking for a code answered {status}: {answer}").into());
        }
        // The code goes to the address as the server keeps it.
        let code = self
            .outbox
            .last_code_for(&email.trim().to_lowercase())
            .ok_or("no code was sent")?;
        let (status, answer) = self.confirm(&code)?;
        if status != 200 {
            return Err(format!("the code was refused with {status}: {answer}").into());
        }
        text(&answer["secret"])
    }

    fn confirm(&self, code: &str) -> Result<(u16, Value), Failure> {
        let body = json!({ "code": code }).to_string();
        raw(None, "POST", &self.url("/v1/sign-in/confirm"), Some(&body))
    }

    /// Creates a token from a session and returns its secret.
    fn token(&self, session: &str) -> Result<String, Failure> {
        let (status, answer) = raw(
            Some(session),
            "POST",
            &self.url("/v1/tokens"),
            Some(r#"{"label":"work laptop"}"#),
        )?;
        if status != 200 {
            return Err(format!("creating a token answered {status}: {answer}").into());
        }
        text(&answer["secret"])
    }

    fn me(&self, credential: &str) -> Result<(u16, Value), Failure> {
        raw(Some(credential), "GET", &self.url("/v1/me"), None)
    }

    fn new_project(&self, credential: &str) -> Result<u64, StoreError> {
        HttpStore::create_project(&self.address, credential)
    }

    fn store(&self, project: u64, credential: &str) -> HttpStore {
        HttpStore::new(&self.address, project).signed_in(credential)
    }
}

fn text(value: &Value) -> Result<String, Failure> {
    Ok(value
        .as_str()
        .ok_or_else(|| format!("expected text, got {value}"))?
        .to_owned())
}

fn code_of(answer: &Value) -> &Value {
    &answer["error"]["code"]
}

// --- Signing in --------------------------------------------------------------

#[test]
fn a_person_signs_in_with_the_code_sent_to_their_address() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("  Ada@Example.org ")?;
    assert!(session.starts_with("trame_session_"));

    let (status, me) = server.me(&session)?;
    assert_eq!(status, 200);
    assert_eq!(
        me,
        json!({
            "person": { "id": 1, "name": "ada", "email": "ada@example.org" },
            "signed_in_with": "session"
        })
    );
    Ok(())
}

#[test]
fn signing_in_again_reaches_the_same_account_and_another_address_another_one() -> TestResult {
    let server = Server::start()?;
    let first = server.sign_in("ada@example.org")?;
    let again = server.sign_in("ADA@example.org")?;
    let other = server.sign_in("grace@example.org")?;
    assert_ne!(first, again);
    assert_eq!(
        server.me(&first)?.1["person"],
        server.me(&again)?.1["person"]
    );
    assert_ne!(
        server.me(&first)?.1["person"]["id"],
        server.me(&other)?.1["person"]["id"]
    );
    Ok(())
}

#[test]
fn a_sign_in_code_works_once_and_an_unknown_one_never() -> TestResult {
    let server = Server::start()?;
    server.sign_in("ada@example.org")?;
    let code = server
        .outbox
        .last_code_for("ada@example.org")
        .ok_or("no code")?;

    let (status, answer) = server.confirm(&code)?;
    assert_eq!(
        (status, code_of(&answer)),
        (422, &json!("sign_in_code_refused"))
    );
    assert!(answer.get("secret").is_none());

    let (status, answer) = server.confirm("trame_code_guess")?;
    assert_eq!(
        (status, code_of(&answer)),
        (422, &json!("sign_in_code_refused"))
    );
    Ok(())
}

#[test]
fn asking_for_a_code_does_not_tell_whether_the_address_has_an_account() -> TestResult {
    let server = Server::start()?;
    server.sign_in("ada@example.org")?;
    let ask = |email: &str| {
        let body = json!({ "email": email }).to_string();
        raw(None, "POST", &server.url("/v1/sign-in"), Some(&body))
    };
    assert_eq!(ask("ada@example.org")?, ask("nobody@example.org")?);
    // The answer never carries the code: it only travels by email.
    assert_eq!(ask("ada@example.org")?, (200, json!({})));

    let sent = server.outbox.count();
    let (status, answer) = ask("not an address")?;
    assert_eq!((status, code_of(&answer)), (400, &json!("bad_request")));
    assert_eq!(server.outbox.count(), sent);
    Ok(())
}

// --- Credentials -------------------------------------------------------------

#[test]
fn without_a_valid_credential_nothing_is_answered() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let project = server.new_project(&session)?;

    let routes = [
        ("GET", format!("/v1/projects/{project}/signals")),
        ("GET", format!("/v1/projects/{project}/intents/1")),
        // A project that does not exist answers the same: a stranger does
        // not learn which projects there are.
        ("GET", "/v1/projects/999/signals".to_owned()),
        ("POST", "/v1/projects".to_owned()),
        ("POST", format!("/v1/projects/{project}/runs/1/resume")),
        ("GET", "/v1/me".to_owned()),
        ("POST", "/v1/sign-out".to_owned()),
    ];
    for credential in [None, Some("trame_token_guess"), Some("")] {
        for (method, path) in &routes {
            let (status, answer) = raw(credential, method, &server.url(path), None)?;
            assert_eq!(
                (status, code_of(&answer)),
                (401, &json!("not_signed_in")),
                "{method} {path} with {credential:?}"
            );
        }
    }
    // A write with a body is refused before the body is acted on.
    let signal = r#"{"summary":"s","source":{"kind":"person","name":"Ada"}}"#;
    let signals = server.url(&format!("/v1/projects/{project}/signals"));
    let (status, _) = raw(None, "POST", &signals, Some(signal))?;
    assert_eq!(status, 401);
    assert!(server.store(project, &session).signals()?.is_empty());

    // The client reports it as an error that says what to do.
    let Err(StoreError::Backend(detail)) = HttpStore::new(&server.address, project).signals()
    else {
        return Err("a request without credential was answered".into());
    };
    assert!(detail.to_string().contains("sign in first"), "{detail}");
    Ok(())
}

#[test]
fn a_session_creates_tokens_and_a_token_cannot() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let token = server.token(&session)?;
    assert!(token.starts_with("trame_token_"));

    let (_, me) = server.me(&token)?;
    assert_eq!(me["signed_in_with"], "token");
    assert_eq!(me["person"]["email"], "ada@example.org");

    let tokens = server.url("/v1/tokens");
    let (status, answer) = raw(Some(&token), "POST", &tokens, Some(r#"{"label":"more"}"#))?;
    assert_eq!(status, 403);
    assert_eq!(
        answer["error"],
        json!({ "code": "needs_session", "action": "create a token" })
    );

    let (status, answer) = raw(Some(&session), "POST", &tokens, Some(r#"{"label":"  "}"#))?;
    assert_eq!((status, code_of(&answer)), (400, &json!("bad_request")));
    Ok(())
}

#[test]
fn signing_out_ends_that_credential_and_no_other() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let token = server.token(&session)?;

    let (status, _) = raw(Some(&session), "POST", &server.url("/v1/sign-out"), None)?;
    assert_eq!(status, 200);
    assert_eq!(server.me(&session)?.0, 401);
    assert_eq!(server.me(&token)?.0, 200);

    let (status, _) = raw(Some(&token), "POST", &server.url("/v1/sign-out"), None)?;
    assert_eq!(status, 200);
    assert_eq!(server.me(&token)?.0, 401);
    Ok(())
}

// --- Who acts ----------------------------------------------------------------

#[test]
fn a_client_cannot_declare_itself_a_person() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let token = server.token(&session)?;
    let project = server.new_project(&session)?;
    let mut with_token = server.store(project, &token);

    // An agent session says which agent it is, and is believed.
    let by_agent = with_token.file_signal("from the agent", &Actor::agent("claude")?)?;
    assert_eq!(by_agent.source(), &Actor::agent("claude")?);

    // It says it is Grace: the server records the person the token is for.
    let by_hand = with_token.file_signal("by hand", &Actor::person("Grace")?)?;
    assert_eq!(by_hand.source(), &Actor::person("ada")?);

    // The same holds for every kind of write.
    let intent = with_token.propose_intent(IntentKind::Feature, "t", "r", &Actor::person("G")?)?;
    assert_eq!(intent.proposed_by(), &Actor::person("ada")?);
    let decision = with_token.record_decision("t", "c", "r", &Actor::person("G")?)?;
    assert_eq!(decision.author(), &Actor::person("ada")?);
    let run = with_token.start_run(&Actor::person("G")?, None, None)?;
    assert_eq!(run.author(), &Actor::person("ada")?);
    let intent = with_token.propose_criterion(intent.id(), "c", &Actor::agent("claude")?)?;
    let criterion = intent.criteria().first().ok_or("no criterion")?.id();
    let proof = with_token.attach_proof(ProofProposal {
        criterion,
        commit: CommitSha::parse(&"ab".repeat(20))?,
        verdict: Verdict::Established,
        claimed_level: Level::T0,
        evidence: Evidence::Claim {
            note: "done".into(),
        },
        covers: Vec::new(),
        author: Actor::person("Grace")?,
    })?;
    assert_eq!(proof.author(), &Actor::person("ada")?);

    // What is stored is what was answered.
    let sources: Vec<Actor> = with_token
        .signals()?
        .iter()
        .map(|s| s.source().clone())
        .collect();
    assert_eq!(sources, [Actor::agent("claude")?, Actor::person("ada")?]);
    Ok(())
}

#[test]
fn a_session_acts_as_its_person_and_never_as_an_agent() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let project = server.new_project(&session)?;
    let mut in_browser = server.store(project, &session);

    let signal = in_browser.file_signal("s", &Actor::person("Somebody Else")?)?;
    assert_eq!(signal.source(), &Actor::person("ada")?);

    let signals = server.url(&format!("/v1/projects/{project}/signals"));
    let as_agent = r#"{"summary":"s","source":{"kind":"agent","name":"claude"}}"#;
    let (status, answer) = raw(Some(&session), "POST", &signals, Some(as_agent))?;
    assert_eq!((status, code_of(&answer)), (403, &json!("not_allowed")));
    assert_eq!(in_browser.signals()?.len(), 1);
    Ok(())
}

#[test]
fn an_intent_is_approved_from_a_session_and_never_with_a_token() -> TestResult {
    let server = Server::start()?;
    let session = server.sign_in("ada@example.org")?;
    let token = server.token(&session)?;
    let project = server.new_project(&session)?;
    let mut with_token = server.store(project, &token);
    let agent = Actor::agent("claude")?;
    let intent = with_token.propose_intent(IntentKind::Feature, "t", "r", &agent)?;
    with_token.propose_criterion(intent.id(), "c", &agent)?;

    // The token says a person approves. Locally that is enough; here not.
    let approval = server.url(&format!(
        "/v1/projects/{project}/intents/{}/approval",
        intent.id().get()
    ));
    for declared in ["person", "agent"] {
        let body = json!({ "by": { "kind": declared, "name": "ada" } }).to_string();
        let (status, answer) = raw(Some(&token), "POST", &approval, Some(&body))?;
        assert_eq!(status, 403, "{answer}");
        assert_eq!(
            answer["error"],
            json!({ "code": "needs_session", "action": "approve an intent" })
        );
    }
    let refused = with_token.approve_intent(intent.id(), &Actor::person("ada")?);
    assert!(matches!(refused, Err(StoreError::Backend(_))));
    assert!(!with_token.intent(intent.id())?.is_approved());

    // The person, signed in themselves, approves. The name they declare
    // does not matter.
    let mut in_browser = server.store(project, &session);
    let approved = in_browser.approve_intent(intent.id(), &Actor::person("Somebody Else")?)?;
    assert_eq!(
        approved.approval(),
        &Approval::Approved {
            by: Actor::person("ada")?
        }
    );
    Ok(())
}

// --- On Postgres -------------------------------------------------------------

/// A database of its own, dropped at the end of the test.
struct TestDb {
    admin_url: String,
    url: String,
    name: String,
}

impl TestDb {
    fn migrated(tag: &str) -> Result<Self, Failure> {
        let admin_url = std::env::var("TRAME_TEST_POSTGRES_URL")
            .map_err(|_| "set TRAME_TEST_POSTGRES_URL to run the Postgres tests")?;
        let Some((server, _)) = admin_url.rsplit_once('/') else {
            return Err("TRAME_TEST_POSTGRES_URL must end with a database name".into());
        };
        let name = format!("trame_test_accounts_{tag}_{}", std::process::id());
        postgres::Client::connect(&admin_url, postgres::NoTls)?
            .batch_execute(&format!("CREATE DATABASE {name}"))?;
        let db = Self {
            url: format!("{server}/{name}"),
            admin_url,
            name,
        };
        db.database()?.migrate()?;
        Ok(db)
    }

    fn database(&self) -> Result<Database, StoreError> {
        Database::at(&self.url)
    }

    fn raw(&self) -> Result<postgres::Client, postgres::Error> {
        postgres::Client::connect(&self.url, postgres::NoTls)
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if let Ok(mut admin) = postgres::Client::connect(&self.admin_url, postgres::NoTls) {
            let _ = admin.batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name));
        }
    }
}

#[test]
#[ignore = "needs Postgres: set TRAME_TEST_POSTGRES_URL"]
fn the_same_journey_works_with_accounts_in_postgres_which_holds_no_secret() -> TestResult {
    let db = TestDb::migrated("journey")?;
    let server = Server::with(Arc::new(db.database()?))?;

    let session = server.sign_in("Ada@example.org")?;
    let code = server
        .outbox
        .last_code_for("ada@example.org")
        .ok_or("no code")?;
    assert_eq!(server.confirm(&code)?.0, 422);
    let again = server.sign_in("ada@example.org")?;
    assert_eq!(
        server.me(&session)?.1["person"],
        server.me(&again)?.1["person"]
    );
    let other = server.sign_in("grace@example.org")?;
    assert_ne!(
        server.me(&session)?.1["person"]["id"],
        server.me(&other)?.1["person"]["id"]
    );

    let token = server.token(&session)?;
    assert_eq!(server.me(&token)?.1["signed_in_with"], "token");
    assert_eq!(server.me(&session)?.1["signed_in_with"], "session");
    assert_eq!(server.me("trame_token_guess")?.0, 401);

    let project = server.new_project(&token)?;
    let signal = server
        .store(project, &token)
        .file_signal("s", &Actor::person("Grace")?)?;
    assert_eq!(signal.source(), &Actor::person("ada")?);

    // Nothing in the database lets its reader act as someone.
    let mut raw_db = db.raw()?;
    let mut stored = String::new();
    for table in ["users", "sign_in_codes", "credentials"] {
        for row in raw_db.query(&format!("SELECT t::text FROM {table} t"), &[])? {
            stored.push_str(&row.try_get::<_, String>(0)?);
        }
    }
    assert!(stored.contains("ada@example.org"));
    for secret in [&session, &again, &other, &token, &code] {
        let random_part = secret.rsplit('_').next().ok_or("empty secret")?;
        assert!(!stored.contains(random_part));
    }

    let (status, _) = raw(Some(&session), "POST", &server.url("/v1/sign-out"), None)?;
    assert_eq!(status, 200);
    assert_eq!(server.me(&session)?.0, 401);
    assert_eq!(server.me(&token)?.0, 200);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAME_TEST_POSTGRES_URL"]
fn a_code_and_a_session_stop_working_when_they_are_too_old() -> TestResult {
    let db = TestDb::migrated("expiry")?;
    let server = Server::with(Arc::new(db.database()?))?;
    let mut raw_db = db.raw()?;

    // A code is good for a quarter of an hour, a session for thirty days.
    let session = server.sign_in("ada@example.org")?;
    let minutes: f64 = raw_db
        .query_one(
            "SELECT EXTRACT(EPOCH FROM (expires_at - created_at))::float8 / 60
             FROM credentials WHERE kind = 'session'",
            &[],
        )?
        .try_get(0)?;
    assert!((minutes - 30.0 * 24.0 * 60.0).abs() < 1.0, "{minutes}");

    let body = json!({ "email": "ada@example.org" }).to_string();
    raw(None, "POST", &server.url("/v1/sign-in"), Some(&body))?;
    let left: f64 = raw_db
        .query_one(
            "SELECT EXTRACT(EPOCH FROM (expires_at - now()))::float8 / 60 FROM sign_in_codes",
            &[],
        )?
        .try_get(0)?;
    assert!(left > 14.0 && left <= 15.0, "{left}");

    // Time passes.
    raw_db.batch_execute(
        "UPDATE sign_in_codes SET expires_at = now() - interval '1 second';
         UPDATE credentials SET expires_at = now() - interval '1 second'",
    )?;
    let code = server
        .outbox
        .last_code_for("ada@example.org")
        .ok_or("no code")?;
    let (status, answer) = server.confirm(&code)?;
    assert_eq!(
        (status, code_of(&answer)),
        (422, &json!("sign_in_code_refused"))
    );
    assert_eq!(server.me(&session)?.0, 401);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAME_TEST_POSTGRES_URL"]
fn no_credential_in_postgres_is_believed_on_its_word() -> TestResult {
    let db = TestDb::migrated("kinds")?;
    let database = db.database()?;
    let server = Server::with(Arc::new(db.database()?))?;
    let session = server.sign_in("ada@example.org")?;
    let token = server.token(&session)?;

    assert!(matches!(
        database.caller(&Digest::of(&session))?,
        Some(Caller::Session(_))
    ));
    assert!(matches!(
        database.caller(&Digest::of(&token))?,
        Some(Caller::Token(_))
    ));
    assert_eq!(database.caller(&Digest::of("anything"))?, None);
    // The schema knows no third kind.
    let other_kind = db.raw()?.batch_execute(
        "INSERT INTO credentials (digest, user_id, kind)
         VALUES (sha256('x'), 1, 'trusted')",
    );
    assert!(other_kind.is_err());
    Ok(())
}
