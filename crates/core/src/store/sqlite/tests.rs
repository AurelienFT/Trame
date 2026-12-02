use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::{Approval, Error, Moment};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A database file in its own temporary directory, removed on drop.
struct TempDb {
    dir: PathBuf,
}

impl TempDb {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tramed-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    fn path(&self) -> PathBuf {
        self.dir.join("tramed.db")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ada() -> Result<Actor, Error> {
    Actor::person("Ada")
}

fn claude() -> Result<Actor, Error> {
    Actor::agent("claude")
}

fn intent_with_criterion(store: &mut SqliteStore) -> Result<Intent, Box<dyn std::error::Error>> {
    let intent = store.propose_intent(
        IntentKind::Feature,
        "List intents",
        "Visibility",
        &claude()?,
    )?;
    Ok(store.propose_criterion(intent.id(), "Lists every intent", &claude()?)?)
}

fn count(store: &SqliteStore, table: &str) -> rusqlite::Result<i64> {
    store
        .conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
}

fn reopen(path: &Path) -> Result<SqliteStore, StoreError> {
    SqliteStore::open(path)
}

// --- The contract every store keeps ------------------------------------------

/// A project kept in one database file, opened afresh by each reader.
impl crate::store::suite::Project for TempDb {
    fn open(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(SqliteStore::open(self.path())?))
    }
}

#[test]
fn sqlite_passes_every_case_of_the_store_suite() -> TestResult {
    let passed = crate::store::suite::run(TempDb::new)?;
    assert_eq!(passed, crate::store::suite::CASES.len());
    Ok(())
}

/// A broken backend: every reader gets its own empty database, so nothing
/// written is ever found by someone else.
struct Forgetful;

impl crate::store::suite::Project for Forgetful {
    fn open(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(SqliteStore::open_in_memory()?))
    }
}

#[test]
fn the_store_suite_fails_a_backend_that_loses_what_was_written() {
    let fresh = || Ok::<_, StoreError>(Forgetful);
    let Err(failures) = crate::store::suite::run(fresh) else {
        panic!("a store that forgets everything passed the suite");
    };
    let names = failures.names();
    assert!(names.contains(&"what_is_written_is_what_another_reader_finds"));
    assert!(names.contains(&"a_plan_is_kept_with_steps_after_their_dependencies"));
    assert!(names.contains(&"the_store_grants_the_level_not_the_author"));
    // Cases that never read through a second reader still pass.
    assert!(!names.contains(&"signals_are_kept_in_order_with_their_source"));
    let report = failures.to_string();
    assert!(report.contains("store case(s) failed"));
    assert!(report.contains("suite.rs"), "{report}");
}

#[test]
fn the_store_suite_reports_a_project_that_cannot_be_made() {
    let fresh = || Err::<Forgetful, _>("no database here");
    let Err(failures) = crate::store::suite::run(fresh) else {
        panic!("the suite passed without any project");
    };
    assert_eq!(failures.names().len(), crate::store::suite::CASES.len());
    assert!(failures.to_string().contains("no database here"));
}

// --- Round trips -----------------------------------------------------------

#[test]
fn signals_round_trip_in_order_with_their_source() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let first = store.file_signal("  panic in init ", &Actor::integration("sentry")?)?;
    let second = store.file_signal("idea: export", &ada()?)?;
    assert_eq!(first.id().get(), 1);
    assert_eq!(second.id().get(), 2);
    assert_eq!(first.summary(), "panic in init");
    assert_eq!(store.signals()?, [first, second]);
    Ok(())
}

#[test]
fn decisions_round_trip() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let d = store.record_decision("Storage", "SQLite", "Concurrent writers", &claude()?)?;
    assert_eq!(store.decisions()?, [d]);
    Ok(())
}

#[test]
fn intent_round_trips_with_criteria_and_authors() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let intent = store.propose_criterion(intent.id(), "Shows approval state", &ada()?)?;
    assert_eq!(intent.criteria().len(), 2);
    assert_eq!(intent.criteria()[1].proposed_by(), &ada()?);
    assert_eq!(store.intent(intent.id())?, intent);
    assert_eq!(store.intents()?, [intent]);
    Ok(())
}

#[test]
fn state_survives_closing_and_reopening_the_file() -> TestResult {
    let db = TempDb::new()?;
    let saved = {
        let mut store = SqliteStore::open(db.path())?;
        store.file_signal("s", &ada()?)?;
        store.record_decision("t", "c", "r", &ada()?)?;
        let intent = intent_with_criterion(&mut store)?;
        store.approve_intent(intent.id(), &ada()?)?
    };
    let store = reopen(&db.path())?;
    assert_eq!(store.intent(saved.id())?, saved);
    assert!(store.intent(saved.id())?.is_approved());
    assert_eq!(store.signals()?.len(), 1);
    assert_eq!(store.decisions()?.len(), 1);
    Ok(())
}

#[test]
fn criterion_ids_are_unique_across_intents() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let a = intent_with_criterion(&mut store)?;
    let b = intent_with_criterion(&mut store)?;
    assert_ne!(a.id(), b.id());
    assert_ne!(a.criteria()[0].id(), b.criteria()[0].id());
    Ok(())
}

// --- Rules hold through the store -------------------------------------------

#[test]
fn an_agent_cannot_approve_and_nothing_is_stored() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let refused = store.approve_intent(intent.id(), &claude()?);
    assert!(matches!(
        refused,
        Err(StoreError::Rule(Error::NotAPerson { .. }))
    ));
    assert_eq!(count(&store, "intent_approvals")?, 0);
    assert!(!store.intent(intent.id())?.is_approved());
    Ok(())
}

#[test]
fn approval_is_stored_with_the_person_who_gave_it() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    store.approve_intent(intent.id(), &ada()?)?;
    let loaded = store.intent(intent.id())?;
    assert_eq!(loaded.approval(), &Approval::Approved { by: ada()? });
    let twice = store.approve_intent(intent.id(), &ada()?);
    assert!(matches!(
        twice,
        Err(StoreError::Rule(Error::AlreadyApproved))
    ));
    Ok(())
}

#[test]
fn a_criterion_added_after_approval_makes_the_stored_intent_pending() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    store.approve_intent(intent.id(), &ada()?)?;
    store.propose_criterion(intent.id(), "One more", &claude()?)?;
    drop(store);

    let mut store = reopen(&db.path())?;
    let loaded = store.intent(intent.id())?;
    assert_eq!(loaded.approval(), &Approval::Pending);
    assert_eq!(loaded.criteria().len(), 2);

    let again = store.approve_intent(intent.id(), &ada()?)?;
    assert!(again.is_approved());
    assert!(store.intent(intent.id())?.is_approved());
    Ok(())
}

#[test]
fn approval_without_criteria_is_refused() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = store.propose_intent(IntentKind::Fix, "t", "r", &ada()?)?;
    let refused = store.approve_intent(intent.id(), &ada()?);
    assert!(matches!(refused, Err(StoreError::Rule(Error::NoCriteria))));
    Ok(())
}

#[test]
fn a_refused_write_stores_nothing() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    assert!(matches!(
        store.propose_intent(IntentKind::Feature, " ", "r", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("title")))
    ));
    assert!(matches!(
        store.file_signal("", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("summary")))
    ));
    assert!(matches!(
        store.record_decision("t", "c", "", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("reason")))
    ));
    let intent = store.propose_intent(IntentKind::Feature, "t", "r", &ada()?)?;
    assert!(matches!(
        store.propose_criterion(intent.id(), "  ", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("criterion")))
    ));
    assert_eq!(count(&store, "intents")?, 1);
    assert_eq!(count(&store, "signals")?, 0);
    assert_eq!(count(&store, "decisions")?, 0);
    assert_eq!(count(&store, "criteria")?, 0);
    Ok(())
}

#[test]
fn unknown_intent_is_not_found() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let missing = IntentId::new(9);
    let not_found = |r: Result<Intent, StoreError>| {
        matches!(
            r,
            Err(StoreError::NotFound {
                what: "intent",
                id: 9
            })
        )
    };
    assert!(not_found(store.intent(missing)));
    assert!(not_found(store.propose_criterion(missing, "c", &ada()?)));
    assert!(not_found(store.approve_intent(missing, &ada()?)));
    assert_eq!(count(&store, "criteria")?, 0);
    Ok(())
}

// --- The schema helps -------------------------------------------------------

#[test]
fn schema_refuses_an_approval_by_a_non_person() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let agent = actor_id(&store.conn, &claude()?)?;
    let direct = store.conn.execute(
        "INSERT INTO intent_approvals (intent, last_criterion, approved_by) VALUES (?1, ?2, ?3)",
        params![
            to_db(intent.id().get())?,
            to_db(intent.criteria()[0].id().get())?,
            agent
        ],
    );
    assert!(direct.is_err());
    assert_eq!(count(&store, "intent_approvals")?, 0);
    Ok(())
}

#[test]
fn schema_refuses_an_approval_that_covers_another_intents_criterion() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let a = intent_with_criterion(&mut store)?;
    let b = intent_with_criterion(&mut store)?;
    let person = actor_id(&store.conn, &ada()?)?;
    let direct = store.conn.execute(
        "INSERT INTO intent_approvals (intent, last_criterion, approved_by) VALUES (?1, ?2, ?3)",
        params![
            to_db(a.id().get())?,
            to_db(b.criteria()[0].id().get())?,
            person
        ],
    );
    assert!(direct.is_err());
    Ok(())
}

#[test]
fn facts_cannot_be_updated_or_deleted() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    store.approve_intent(intent.id(), &ada()?)?;
    store.file_signal("s", &ada()?)?;
    store.record_decision("t", "c", "r", &ada()?)?;
    for (table, column) in [
        ("actors", "name"),
        ("signals", "summary"),
        ("intents", "title"),
        ("criteria", "statement"),
        ("intent_approvals", "intent"),
        ("decisions", "title"),
    ] {
        let before = count(&store, table)?;
        assert!(before > 0, "{table} should have a row");
        let update = store
            .conn
            .execute(&format!("UPDATE {table} SET {column} = {column}"), []);
        assert!(update.is_err(), "update of {table} should be refused");
        let delete = store.conn.execute(&format!("DELETE FROM {table}"), []);
        assert!(delete.is_err(), "delete from {table} should be refused");
        assert_eq!(count(&store, table)?, before);
    }
    Ok(())
}

#[test]
fn foreign_keys_are_enforced() -> TestResult {
    let store = SqliteStore::open_in_memory()?;
    let orphan = store.conn.execute(
        "INSERT INTO signals (summary, source) VALUES ('s', 999)",
        [],
    );
    assert!(orphan.is_err());
    Ok(())
}

#[test]
fn data_that_breaks_a_rule_is_reported_as_corrupt_not_loaded() -> TestResult {
    let db = TempDb::new()?;
    drop(SqliteStore::open(db.path())?);
    // Written by something that bypassed Tramed and its schema checks.
    let raw = Connection::open(db.path())?;
    raw.execute_batch(
        "PRAGMA ignore_check_constraints = ON;
         INSERT INTO actors (id, kind, name) VALUES (1, 'robot', 'x');
         INSERT INTO signals (summary, source) VALUES ('s', 1);",
    )?;
    drop(raw);
    let store = reopen(&db.path())?;
    assert!(matches!(store.signals(), Err(StoreError::Corrupt(_))));
    Ok(())
}

// --- Migrations and connection setup ----------------------------------------

#[test]
fn a_new_database_is_at_the_latest_schema_version() -> TestResult {
    let store = SqliteStore::open_in_memory()?;
    assert_eq!(schema_version(&store.conn)? as usize, MIGRATIONS.len());
    Ok(())
}

#[test]
fn reopening_does_not_reapply_migrations() -> TestResult {
    let db = TempDb::new()?;
    {
        let mut store = SqliteStore::open(db.path())?;
        store.file_signal("s", &ada()?)?;
    }
    let store = reopen(&db.path())?;
    assert_eq!(schema_version(&store.conn)? as usize, MIGRATIONS.len());
    assert_eq!(store.signals()?.len(), 1);
    Ok(())
}

#[test]
fn a_database_from_a_newer_tramed_is_refused_untouched() -> TestResult {
    let db = TempDb::new()?;
    drop(SqliteStore::open(db.path())?);
    let newer = u32::try_from(MIGRATIONS.len())? + 1;
    let raw = Connection::open(db.path())?;
    raw.pragma_update(None, "user_version", newer)?;
    drop(raw);

    match SqliteStore::open(db.path()) {
        Err(StoreError::SchemaTooNew { found, supported }) => {
            assert_eq!(found, newer);
            assert_eq!(supported, newer - 1);
        }
        other => return Err(format!("expected SchemaTooNew, got {other:?}").into()),
    }
    let raw = Connection::open(db.path())?;
    assert_eq!(schema_version(&raw)?, newer);
    Ok(())
}

#[test]
fn a_file_database_uses_wal_and_foreign_keys() -> TestResult {
    let db = TempDb::new()?;
    let store = SqliteStore::open(db.path())?;
    let mode: String = store
        .conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
    let fk: i64 = store
        .conn
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    assert_eq!(mode.to_lowercase(), "wal");
    assert_eq!(fk, 1);
    Ok(())
}

// --- Several writers --------------------------------------------------------

#[test]
fn several_connections_can_open_a_fresh_database_and_write_at_once() -> TestResult {
    const WRITERS: usize = 8;
    const EACH: usize = 25;
    let db = TempDb::new()?;
    let path = db.path();

    let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..WRITERS)
            .map(|w| {
                let path = path.clone();
                scope.spawn(move || -> Result<(), String> {
                    // Each thread stands for a separate process: its own
                    // connection, opened while others open and migrate too.
                    let mut store = SqliteStore::open(&path).map_err(|e| e.to_string())?;
                    let who = Actor::agent(format!("writer-{w}")).map_err(|e| e.to_string())?;
                    for n in 0..EACH {
                        store
                            .file_signal(&format!("signal {w}/{n}"), &who)
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("writer panicked".into())))
            .collect()
    });
    for result in results {
        result?;
    }

    let signals = reopen(&path)?.signals()?;
    assert_eq!(signals.len(), WRITERS * EACH);
    let mut ids: Vec<u64> = signals.iter().map(|s| s.id().get()).collect();
    ids.dedup();
    assert_eq!(ids.len(), WRITERS * EACH, "identifiers must be unique");
    Ok(())
}

mod work;

// --- Moving a whole project ------------------------------------------------

/// What a store reads back, for comparing two stores.
#[derive(Debug, PartialEq)]
struct Read {
    signals: Vec<Signal>,
    decisions: Vec<Decision>,
    plans: Vec<Plan>,
    runs: Vec<Run>,
    proofs: Vec<Proof>,
}

fn read(store: &SqliteStore) -> Result<Read, StoreError> {
    let mut plans = Vec::new();
    let mut proofs = Vec::new();
    for intent in store.intents()? {
        plans.extend(store.plans_for(intent.id())?);
        for criterion in intent.criteria() {
            proofs.extend(store.proofs_for(criterion.id())?);
        }
    }
    Ok(Read {
        signals: store.signals()?,
        decisions: store.decisions()?,
        plans,
        runs: store.runs()?,
        proofs,
    })
}

fn filled() -> Result<SqliteStore, Box<dyn std::error::Error>> {
    let mut store = SqliteStore::open_in_memory()?;
    crate::store::suite::fill(&mut store)?;
    Ok(store)
}

#[test]
fn a_project_restored_from_its_archive_reads_the_same() -> TestResult {
    let from = filled()?;
    let archive = from.archive()?;
    let mut to = SqliteStore::open_in_memory()?;
    to.restore(&archive)?;

    assert_eq!(read(&to)?, read(&from)?);
    assert_eq!(to.archive()?, archive);
    // Numbers are kept, so what is written next carries on from them.
    let next = to.file_signal("after the move", &ada()?)?;
    assert_eq!(next.id().get(), 3);
    Ok(())
}

#[test]
fn an_archive_leaves_approvals_out() -> TestResult {
    let from = filled()?;
    let approved = from.intent(IntentId::new(1))?;
    assert!(approved.is_approved());

    let mut to = SqliteStore::open_in_memory()?;
    to.restore(&from.archive()?)?;
    let arrived = to.intent(IntentId::new(1))?;
    assert_eq!(arrived.approval(), &Approval::Pending);
    assert_eq!(arrived.criteria(), approved.criteria());
    assert_eq!(arrived.title(), approved.title());
    assert_eq!(count(&to, "intent_approvals")?, 0);
    // A person approves it again, as for any intent.
    assert!(to.approve_intent(arrived.id(), &ada()?)?.is_approved());
    Ok(())
}

#[test]
fn a_restored_fact_keeps_its_date() -> TestResult {
    let mut archive = filled()?.archive()?;
    let long_ago = Moment::from_unix_seconds(1_700_000_000);
    for proof in &mut archive.proofs {
        proof.recorded_at = long_ago;
    }
    for intent in &mut archive.intents {
        intent.recorded_at = long_ago;
    }
    let mut to = SqliteStore::open_in_memory()?;
    to.restore(&archive)?;

    assert_eq!(to.proof(ProofId::new(1))?.recorded_at(), long_ago);
    assert_eq!(to.archive()?, archive);
    Ok(())
}

#[test]
fn an_archive_only_goes_into_an_empty_project() -> TestResult {
    let archive = filled()?.archive()?;
    let mut busy = SqliteStore::open_in_memory()?;
    busy.file_signal("already here", &ada()?)?;

    assert!(matches!(
        busy.restore(&archive),
        Err(StoreError::Backend(_))
    ));
    assert_eq!(busy.signals()?.len(), 1);
    assert!(busy.intents()?.is_empty());
    Ok(())
}

#[test]
fn an_archive_that_breaks_a_rule_is_refused_whole() -> TestResult {
    let good = filled()?.archive()?;
    let mut cases: Vec<(&str, crate::Archive)> = Vec::new();

    // The author of a proof raising it.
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

    let mut bad_commit = good.clone();
    if let Some(proof) = bad_commit.proofs.first_mut() {
        proof.commit = "abc".into();
    }
    cases.push(("a commit that is not a full SHA", bad_commit));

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

    let mut nameless = good.clone();
    if let Some(signal) = nameless.signals.first_mut() {
        signal.source.name = " ".into();
    }
    cases.push(("an author without a name", nameless));

    for (what, archive) in cases {
        assert_ne!(archive, good, "{what}: the case changed nothing");
        let mut to = SqliteStore::open_in_memory()?;
        assert!(
            matches!(to.restore(&archive), Err(StoreError::Corrupt(_))),
            "{what} was not refused as the archive's fault"
        );
        assert!(to.archive()?.is_empty(), "{what} left something behind");
        assert_eq!(count(&to, "actors")?, 0, "{what} left an author behind");
    }
    Ok(())
}
