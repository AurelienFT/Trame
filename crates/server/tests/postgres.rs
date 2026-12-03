//! The Postgres store against a real Postgres.
//!
//! These tests need a server and are ignored without one, so that a plain
//! `cargo test` reports them as not run rather than as passed:
//!
//! ```sh
//! docker compose up -d postgres
//! TRAMED_TEST_POSTGRES_URL=postgres://tramed:tramed@127.0.0.1:4003/postgres \
//!     cargo test -p tramed-server -- --include-ignored
//! ```
//!
//! The URL must name a role that may create databases. Each test makes its
//! own database and drops it at the end, so tests do not see each other.

use std::sync::atomic::{AtomicU32, Ordering};

use postgres::{Client, NoTls};
use tramed_core::store::suite;
use tramed_core::{
    Actor, CommitSha, Evidence, Intent, IntentKind, Level, ProofProposal, StepDraft, Store,
    StoreError, Verdict,
};
use tramed_server::postgres::{Database, PostgresStore, ProjectId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const URL_VARIABLE: &str = "TRAMED_TEST_POSTGRES_URL";

/// How many schema scripts this build applies to an empty database.
const SCHEMA_VERSIONS: i64 = 7;

/// A database of its own, dropped at the end of the test.
struct TestDb {
    admin_url: String,
    url: String,
    name: String,
}

impl TestDb {
    /// Creates an empty database, without the Tramed schema.
    fn empty() -> Result<Self, Box<dyn std::error::Error>> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let admin_url = std::env::var(URL_VARIABLE)
            .map_err(|_| format!("set {URL_VARIABLE} to run the Postgres tests"))?;
        let Some((server, _)) = admin_url.rsplit_once('/') else {
            return Err(format!("{URL_VARIABLE} must end with a database name").into());
        };
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tramed_test_{}_{n}", std::process::id());
        Client::connect(&admin_url, NoTls)?.batch_execute(&format!("CREATE DATABASE {name}"))?;
        Ok(Self {
            url: format!("{server}/{name}"),
            admin_url,
            name,
        })
    }

    /// Creates a database with the Tramed schema.
    fn migrated() -> Result<Self, Box<dyn std::error::Error>> {
        let db = Self::empty()?;
        db.database()?.migrate()?;
        Ok(db)
    }

    fn database(&self) -> Result<Database, StoreError> {
        Database::at(&self.url)
    }

    /// A direct connection, to try what the store itself never does.
    fn raw(&self) -> Result<Client, postgres::Error> {
        Client::connect(&self.url, NoTls)
    }

    fn new_project(&self) -> Result<OneProject, StoreError> {
        let database = self.database()?;
        let id = database.create_project()?;
        Ok(OneProject { database, id })
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if let Ok(mut admin) = Client::connect(&self.admin_url, NoTls) {
            let _ = admin.batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name));
        }
    }
}

/// One project, opened afresh by each reader.
struct OneProject {
    database: Database,
    id: ProjectId,
}

impl OneProject {
    fn store(&self) -> Result<PostgresStore, StoreError> {
        self.database.open(self.id)
    }
}

impl suite::Project for OneProject {
    fn open(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(self.store()?))
    }
}

fn ada() -> Result<Actor, tramed_core::Error> {
    Actor::person("Ada")
}

fn claude() -> Result<Actor, tramed_core::Error> {
    Actor::agent("claude")
}

fn intent_with_criterion(store: &mut dyn Store) -> Result<Intent, StoreError> {
    let who = claude()?;
    let intent = store.propose_intent(IntentKind::Feature, "List intents", "Visibility", &who)?;
    store.propose_criterion(intent.id(), "Lists every intent", &who)
}

fn test_proposal(intent: &Intent) -> Result<ProofProposal, Box<dyn std::error::Error>> {
    let Some(criterion) = intent.criteria().first() else {
        return Err("the intent has no criterion".into());
    };
    Ok(ProofProposal {
        criterion: criterion.id(),
        commit: CommitSha::parse(&"ab".repeat(20))?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test { name: "t".into() },
        covers: Vec::new(),
        author: claude()?,
    })
}

/// The message Postgres gave, whatever wraps it.
fn message(error: &postgres::Error) -> String {
    match error.as_db_error() {
        Some(db) => db.message().to_owned(),
        None => error.to_string(),
    }
}

// --- The contract every store keeps ----------------------------------------

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn postgres_passes_every_case_of_the_store_suite() -> TestResult {
    let db = TestDb::migrated()?;
    let passed = suite::run(|| db.new_project())?;
    assert_eq!(passed, suite::CASES.len());
    Ok(())
}

// --- Projects ----------------------------------------------------------------

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn two_projects_share_a_database_and_nothing_else() -> TestResult {
    let db = TestDb::migrated()?;
    let (first, second) = (db.new_project()?, db.new_project()?);
    assert_ne!(first.id, second.id);

    let mut a = first.store()?;
    let mut b = second.store()?;
    let in_a = intent_with_criterion(&mut a)?;
    a.file_signal("only in the first", &ada()?)?;
    let run_a = a.start_run(&claude()?, None, Some("session-1"))?;

    // Numbers are counted per project: the second starts at 1 too.
    let in_b = intent_with_criterion(&mut b)?;
    assert_eq!(in_a.id().get(), 1);
    assert_eq!(in_b.id().get(), 1);
    assert_eq!(in_b.criteria()[0].id().get(), 1);

    assert!(b.signals()?.is_empty());
    assert!(b.runs()?.is_empty());
    assert_eq!(b.run_for_session("session-1")?, None);
    assert!(matches!(
        b.run(run_a.id()),
        Err(StoreError::NotFound { what: "run", id: 1 })
    ));
    assert_eq!(a.signals()?.len(), 1);
    assert_eq!(a.intents()?, [in_a]);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_fact_cannot_point_at_another_projects_data() -> TestResult {
    let db = TestDb::migrated()?;
    let (first, second) = (db.new_project()?, db.new_project()?);
    let intent = intent_with_criterion(&mut first.store()?)?;
    let mut raw = db.raw()?;
    let author: i64 = raw
        .query_one("SELECT id FROM actors WHERE name = 'claude'", &[])?
        .try_get(0)?;

    // A criterion of the second project on an intent of the first.
    let other = i64::try_from(second.id.get())?;
    let intent_id = i64::try_from(intent.id().get())?;
    let crossed = raw.execute(
        "INSERT INTO criteria (project, id, intent, statement, proposed_by)
         VALUES ($1, 1, $2, 'smuggled', $3)",
        &[&other, &intent_id, &author],
    );
    assert!(crossed.is_err(), "the schema let a fact cross projects");
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn an_unknown_project_is_not_found() -> TestResult {
    let db = TestDb::migrated()?;
    let missing = db.database()?.open(ProjectId::new(41));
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
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn writers_to_one_project_take_turns() -> TestResult {
    let db = TestDb::migrated()?;
    let project = db.new_project()?;
    const WRITERS: u64 = 4;
    const EACH: u64 = 10;

    let handles: Vec<_> = (0..WRITERS)
        .map(|writer| {
            let mut store = project.store()?;
            Ok(std::thread::spawn(move || -> Result<(), StoreError> {
                let who = Actor::agent(format!("writer-{writer}"))?;
                for n in 0..EACH {
                    store.file_signal(&format!("signal {n} of writer {writer}"), &who)?;
                }
                Ok(())
            }))
        })
        .collect::<Result<_, StoreError>>()?;
    for handle in handles {
        match handle.join() {
            Ok(outcome) => outcome?,
            Err(_) => return Err("a writer panicked".into()),
        }
    }

    // No number was given twice and none was skipped.
    let ids: Vec<u64> = project
        .store()?
        .signals()?
        .iter()
        .map(|signal| signal.id().get())
        .collect();
    assert_eq!(ids, (1..=WRITERS * EACH).collect::<Vec<_>>());
    Ok(())
}

// --- The schema helps --------------------------------------------------------

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn facts_cannot_be_updated_deleted_or_truncated() -> TestResult {
    let db = TestDb::migrated()?;
    let project = db.new_project()?;
    let mut store = project.store()?;
    let intent = intent_with_criterion(&mut store)?;
    store.approve_intent(intent.id(), &ada()?)?;
    store.file_signal("s", &ada()?)?;
    store.record_decision("t", "c", "r", &ada()?)?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[
            StepDraft {
                title: "a".into(),
                depends_on: vec![],
            },
            StepDraft {
                title: "b".into(),
                depends_on: vec![0],
            },
        ],
    )?;
    let run = store.start_run(&claude()?, Some("feat/x"), Some("s"))?;
    store.assign_run(run.id(), intent.id(), Some(plan.steps()[0].id()))?;
    store.end_run(run.id(), "done")?;
    let mut proposal = test_proposal(&intent)?;
    proposal.covers = vec![tramed_core::RepoPath::parse("src")?];
    store.attach_proof(proposal)?;
    drop(store);

    let mut raw = db.raw()?;
    // Each table with a column to try an update on.
    let tables = [
        ("projects", "id"),
        ("actors", "name"),
        ("signals", "summary"),
        ("intents", "title"),
        ("criteria", "statement"),
        ("intent_approvals", "intent"),
        ("decisions", "title"),
        ("plans", "intent"),
        ("steps", "title"),
        ("step_dependencies", "step"),
        ("runs", "branch"),
        ("run_assignments", "intent"),
        ("run_events", "reason"),
        ("proofs", "verdict"),
        ("proof_evidence", "detail"),
        ("proof_paths", "path"),
        ("project_imports", "imported_by"),
    ];
    // Nothing in this test moved a project here: say one was, by hand.
    raw.batch_execute(
        "INSERT INTO project_imports (project, imported_by) SELECT id, 'ada' FROM projects",
    )?;
    // Every table that holds project data is in the list. Accounts,
    // credentials, organisations and a project's name are not facts: a
    // session ends, a member is removed, a project is renamed.
    let in_schema: i64 = raw
        .query_one(
            "SELECT COUNT(*) FROM information_schema.tables
             WHERE table_schema = 'public' AND table_name NOT IN
                 ('schema_migrations', 'users', 'sign_in_codes', 'credentials',
                  'organisations', 'memberships', 'project_names')",
            &[],
        )?
        .try_get(0)?;
    assert_eq!(usize::try_from(in_schema)?, tables.len());

    for (table, column) in tables {
        let count = |raw: &mut Client| -> Result<i64, postgres::Error> {
            raw.query_one(&format!("SELECT COUNT(*) FROM {table}"), &[])?
                .try_get(0)
        };
        let before = count(&mut raw)?;
        assert!(before > 0, "{table} has no row to try on");
        for sql in [
            format!("UPDATE {table} SET {column} = {column}"),
            format!("DELETE FROM {table}"),
            format!("TRUNCATE {table} CASCADE"),
        ] {
            let Err(refused) = raw.batch_execute(&sql) else {
                panic!("`{sql}` was accepted");
            };
            assert_eq!(message(&refused), "facts are append-only", "{sql}");
        }
        assert_eq!(count(&mut raw)?, before);
    }
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn the_schema_refuses_what_the_rules_refuse() -> TestResult {
    let db = TestDb::migrated()?;
    let project = db.new_project()?;
    let mut store = project.store()?;
    let mine = intent_with_criterion(&mut store)?;
    let other = intent_with_criterion(&mut store)?;
    let plan_of_mine = store.write_plan(
        mine.id(),
        &claude()?,
        &[StepDraft {
            title: "a".into(),
            depends_on: vec![],
        }],
    )?;
    let plan_of_other = store.write_plan(
        other.id(),
        &claude()?,
        &[StepDraft {
            title: "b".into(),
            depends_on: vec![],
        }],
    )?;
    let run = store.start_run(&claude()?, None, None)?;
    let proof = store.attach_proof(test_proposal(&mine)?)?;
    store.file_signal("so that Ada is a known actor", &ada()?)?;
    drop(store);

    let mut raw = db.raw()?;
    let p = i64::try_from(project.id.get())?;
    let id = |n: u64| i64::try_from(n);
    let actor = |raw: &mut Client, name: &str| -> Result<i64, postgres::Error> {
        raw.query_one("SELECT id FROM actors WHERE name = $1", &[&name])?
            .try_get(0)
    };
    let (agent, person) = (actor(&mut raw, "claude")?, actor(&mut raw, "Ada")?);
    let refusal = |outcome: Result<u64, postgres::Error>| match outcome {
        Ok(_) => "accepted".to_owned(),
        Err(error) => message(&error),
    };

    // An approval by an agent.
    let by_agent = raw.execute(
        "INSERT INTO intent_approvals (project, intent, last_criterion, approved_by)
         VALUES ($1, $2, $3, $4)",
        &[
            &p,
            &id(mine.id().get())?,
            &id(mine.criteria()[0].id().get())?,
            &agent,
        ],
    );
    assert_eq!(refusal(by_agent), "only a person can approve an intent");

    // An approval that covers another intent's criterion.
    let crossed = raw.execute(
        "INSERT INTO intent_approvals (project, intent, last_criterion, approved_by)
         VALUES ($1, $2, $3, $4)",
        &[
            &p,
            &id(mine.id().get())?,
            &id(other.criteria()[0].id().get())?,
            &person,
        ],
    );
    assert!(refusal(crossed).contains("foreign key"));

    // A dependency on a step of another plan.
    let across_plans = raw.execute(
        "INSERT INTO step_dependencies (project, plan, step, depends_on) VALUES ($1, $2, $3, $4)",
        &[
            &p,
            &id(plan_of_mine.id().get())?,
            &id(plan_of_mine.steps()[0].id().get())?,
            &id(plan_of_other.steps()[0].id().get())?,
        ],
    );
    assert!(refusal(across_plans).contains("foreign key"));

    // A run on a step that belongs to another intent's plan.
    let foreign_step = raw.execute(
        "INSERT INTO run_assignments (project, run, intent, step) VALUES ($1, $2, $3, $4)",
        &[
            &p,
            &id(run.id().get())?,
            &id(mine.id().get())?,
            &id(plan_of_other.steps()[0].id().get())?,
        ],
    );
    assert_eq!(
        refusal(foreign_step),
        "a run can only work on a step of a plan of its intent"
    );

    // The author raising its own proof.
    let self_raise = raw.execute(
        "INSERT INTO proof_evidence (project, proof, kind, detail, added_by)
         VALUES ($1, $2, 'reproduction', 'r', $3)",
        &[&p, &id(proof.id().get())?, &agent],
    );
    assert_eq!(
        refusal(self_raise),
        "the author of a proof cannot raise its level"
    );

    // A proof whose first evidence is not its author's.
    raw.execute(
        "INSERT INTO proofs (project, id, criterion, commit_sha, verdict, claimed_level, author)
         VALUES ($1, 99, $2, $3, 'owed', 'T0', $4)",
        &[
            &p,
            &id(mine.criteria()[0].id().get())?,
            &"ab".repeat(20),
            &agent,
        ],
    )?;
    let not_the_authors = raw.execute(
        "INSERT INTO proof_evidence (project, proof, kind, detail, added_by)
         VALUES ($1, 99, 'claim', 'c', $2)",
        &[&p, &person],
    );
    assert_eq!(
        refusal(not_the_authors),
        "the first evidence of a proof comes from its author"
    );

    // An abbreviated or uppercase commit.
    for sha in ["abc123".to_owned(), "AB".repeat(20)] {
        let bad_commit = raw.execute(
            "INSERT INTO proofs (project, id, criterion, commit_sha, verdict, claimed_level, author)
             VALUES ($1, 98, $2, $3, 'owed', 'T0', $4)",
            &[&p, &id(mine.criteria()[0].id().get())?, &sha, &agent],
        );
        assert!(refusal(bad_commit).contains("check constraint"), "{sha}");
    }

    // No column holds a granted level: only the claimed one is stored.
    let level_columns: i64 = raw
        .query_one(
            "SELECT COUNT(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND column_name LIKE '%level%'",
            &[],
        )?
        .try_get(0)?;
    assert_eq!(level_columns, 1);
    Ok(())
}

// --- Migrations ----------------------------------------------------------------

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_database_without_the_schema_is_not_opened() -> TestResult {
    let db = TestDb::empty()?;
    let Err(refused) = db.database()?.open(ProjectId::new(1)) else {
        return Err("a database without the schema was opened".into());
    };
    assert!(
        refused.to_string().contains("migrate it first"),
        "{refused}"
    );
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn migrating_again_changes_nothing_and_keeps_the_data() -> TestResult {
    let db = TestDb::migrated()?;
    let project = db.new_project()?;
    let signal = project.store()?.file_signal("kept", &ada()?)?;

    db.database()?.migrate()?;
    db.database()?.migrate()?;

    let applied: i64 = db
        .raw()?
        .query_one("SELECT COUNT(*) FROM schema_migrations", &[])?
        .try_get(0)?;
    assert_eq!(applied, SCHEMA_VERSIONS);
    assert_eq!(project.store()?.signals()?, [signal]);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn several_servers_can_migrate_a_fresh_database_at_once() -> TestResult {
    let db = TestDb::empty()?;
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let database = db.database()?;
            Ok(std::thread::spawn(move || database.migrate()))
        })
        .collect::<Result<_, StoreError>>()?;
    for handle in handles {
        match handle.join() {
            Ok(outcome) => outcome?,
            Err(_) => return Err("a migration panicked".into()),
        }
    }
    let applied: i64 = db
        .raw()?
        .query_one("SELECT COUNT(*) FROM schema_migrations", &[])?
        .try_get(0)?;
    assert_eq!(applied, SCHEMA_VERSIONS);
    db.new_project()?.store()?.file_signal("works", &ada()?)?;
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_database_from_a_newer_tramed_is_refused_untouched() -> TestResult {
    let db = TestDb::migrated()?;
    let project = db.new_project()?;
    db.raw()?
        .batch_execute("INSERT INTO schema_migrations (version) VALUES (999)")?;

    let too_new = |outcome: Result<(), StoreError>| {
        matches!(outcome, Err(StoreError::SchemaTooNew { found: 999, .. }))
    };
    assert!(too_new(db.database()?.migrate()));
    assert!(too_new(db.database()?.open(project.id).map(drop)));

    let applied: i64 = db
        .raw()?
        .query_one("SELECT COUNT(*) FROM schema_migrations", &[])?
        .try_get(0)?;
    assert_eq!(applied, SCHEMA_VERSIONS + 1);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_database_at_the_first_version_is_brought_up_with_its_data() -> TestResult {
    // The database as the first version of the server left it.
    let db = TestDb::empty()?;
    db.raw()?.batch_execute(&format!(
        "{}
         CREATE TABLE schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
         );
         INSERT INTO schema_migrations (version) VALUES (1);
         INSERT INTO projects DEFAULT VALUES;
         INSERT INTO actors (kind, name) VALUES ('person', 'Ada');
         INSERT INTO signals (project, id, summary, source) VALUES (1, 1, 'kept', 1);",
        include_str!("../src/postgres/schema/0001_init.sql")
    ))?;
    let database = db.database()?;
    let Err(refused) = database.open(ProjectId::new(1)) else {
        return Err("an older schema was opened without migrating".into());
    };
    assert!(
        refused.to_string().contains("migrate it first"),
        "{refused}"
    );

    database.migrate()?;

    let kept = database.open(ProjectId::new(1))?.signals()?;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].summary(), "kept");
    let applied: i64 = db
        .raw()?
        .query_one("SELECT COUNT(*) FROM schema_migrations", &[])?
        .try_get(0)?;
    assert_eq!(applied, SCHEMA_VERSIONS);
    db.raw()?.batch_execute(
        "SELECT 1 FROM users, sign_in_codes, credentials, organisations, memberships",
    )?;
    // The project made before organisations existed belongs to none.
    let orphans: i64 = db
        .raw()?
        .query_one(
            "SELECT COUNT(*) FROM projects WHERE organisation IS NULL",
            &[],
        )?
        .try_get(0)?;
    assert_eq!(orphans, 1);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn organisations_and_projects_made_before_addresses_get_one_each() -> TestResult {
    use tramed_server::organisations::Organisations;

    // The database as version 4 left it, with names no address was ever
    // checked against.
    let db = TestDb::empty()?;
    db.raw()?.batch_execute(&format!(
        "{}{}{}{}
         CREATE TABLE schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
         );
         INSERT INTO schema_migrations (version) VALUES (1), (2), (3), (4);
         INSERT INTO organisations (name) VALUES
             ('Café du Coin'), ('cafe du coin'), ('Login'), ('!!!'), ('{long}'), ('Écoles N°5');
         INSERT INTO memberships (organisation, email, role)
             SELECT id, 'ada@example.org', 'owner' FROM organisations;
         INSERT INTO projects (organisation, name) VALUES
             (1, 'Web App'), (1, 'web-app'), (1, 'People'), (1, '???'), (2, 'Web App');
         INSERT INTO projects DEFAULT VALUES;",
        include_str!("../src/postgres/schema/0001_init.sql"),
        include_str!("../src/postgres/schema/0002_accounts.sql"),
        include_str!("../src/postgres/schema/0003_organisations.sql"),
        include_str!("../src/postgres/schema/0004_imports.sql"),
        long = "a".repeat(60),
    ))?;
    let database = db.database()?;
    database.migrate()?;

    let organisations = database.of("ada@example.org")?;
    let addresses: Vec<&str> = organisations
        .iter()
        .map(|(organisation, _)| organisation.address.as_str())
        .collect();
    assert_eq!(
        addresses,
        [
            "cafe-du-coin",
            "cafe-du-coin-2",
            "login-3",
            "4",
            "aaaaaaaaaaaaaaaaaaaa-5",
            "ecoles-n-5"
        ]
    );
    // Names are kept as they were.
    assert_eq!(organisations[0].0.name, "Café du Coin");
    // Each address is one the server would give, and none is used twice.
    for (index, address) in addresses.iter().enumerate() {
        assert_eq!(
            tramed_api::address::of_organisation(address).as_deref(),
            Ok(*address)
        );
        assert!(!addresses[..index].contains(address), "{address} twice");
    }

    let projects: Vec<(String, String)> = database
        .projects_in(1)?
        .into_iter()
        .map(|project| (project.name, project.address))
        .collect();
    let expected = [
        ("Web App", "web-app"),
        ("web-app", "web-app-2"),
        ("People", "people-3"),
        ("???", "4"),
    ];
    assert_eq!(projects.len(), expected.len());
    for ((name, address), (expected_name, expected_address)) in projects.iter().zip(expected) {
        assert_eq!(
            (name.as_str(), address.as_str()),
            (expected_name, expected_address)
        );
        assert_eq!(
            tramed_api::address::of_project(address).as_deref(),
            Ok(address.as_str())
        );
    }
    // The same name in another organisation keeps its plain address.
    assert_eq!(database.projects_in(2)?[0].address, "web-app");
    // A project that belongs to no organisation still has no name.
    assert!(database.find_project(6)?.is_none());

    // And new ones follow the rule from here.
    assert!(
        database
            .create("Cafe du coin", "cafe-du-coin", "ada@example.org")?
            .is_none()
    );
    assert!(
        database
            .create_project_in(1, "WEB APP", "web-app")?
            .is_none()
    );
    Ok(())
}
