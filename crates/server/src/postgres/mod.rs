//! The Postgres store.
//!
//! [`PostgresStore`] implements the same [`Store`] trait as the local SQLite
//! store and passes the same suite of cases. It is the second SQL backend,
//! which is what shows the trait does not depend on one database (decision
//! 0006).
//!
//! One database holds every project. A [`PostgresStore`] is bound to one
//! project when it is opened and every query it sends names that project,
//! so it cannot read or write another one. The schema repeats the
//! guarantee: every reference between facts includes the project.
//!
//! As with SQLite, a loaded object is rebuilt by replaying its facts through
//! the domain types, so it has passed the same rules as a new one, and the
//! schema refuses to change or remove a fact (decision 0003).

mod accounts;
mod import;
mod intents;
mod organisations;
mod proofs;
mod work;

use std::sync::Mutex;

use postgres::types::{FromSql, ToSql};
use postgres::{Client, Config, IsolationLevel, NoTls, Row, Transaction};
use tramed_core::{
    Actor, ActorKind, CriterionId, Decision, DecisionId, Evidence, Intent, IntentId, IntentKind,
    Plan, PlanId, Proof, ProofId, ProofProposal, Run, RunId, Signal, SignalId, StepDraft, StepId,
    Store, StoreError,
};

/// The schema, one script per version. Version `n` is `MIGRATIONS[n - 1]`.
const MIGRATIONS: &[&str] = &[
    include_str!("schema/0001_init.sql"),
    include_str!("schema/0002_accounts.sql"),
    include_str!("schema/0003_organisations.sql"),
    include_str!("schema/0004_imports.sql"),
    include_str!("schema/0005_addresses.sql"),
    include_str!("schema/0006_main_branch.sql"),
    include_str!("schema/0007_play_again.sql"),
];

/// Taken while migrating, so two servers starting together do not both
/// apply the same script. Any number works, as long as it stays the same.
const MIGRATION_LOCK: i64 = 8_472_611_001;

/// Identifies a project in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectId(u64);

impl ProjectId {
    /// Wraps a raw identifier.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw identifier.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A Postgres database that holds Tramed projects.
pub struct Database {
    config: Config,
}

impl Database {
    /// Names the database by its connection string, for example
    /// `postgres://user:password@host:5432/tramed`. Nothing is contacted yet.
    pub fn at(url: &str) -> Result<Self, StoreError> {
        Ok(Self {
            config: url.parse().map_err(backend)?,
        })
    }

    fn connect(&self) -> Result<Client, StoreError> {
        self.config.connect(NoTls).map_err(backend)
    }

    /// Checks that the database answers.
    pub fn ping(&self) -> Result<(), StoreError> {
        self.connect()?.batch_execute("SELECT 1").map_err(backend)
    }

    /// Brings the schema to the version this build understands. Safe to call
    /// at every start and from several processes at once. A database written
    /// by a newer Tramed is refused and left untouched.
    pub fn migrate(&self) -> Result<(), StoreError> {
        let supported = supported_version()?;
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK])
            .map_err(backend)?;
        tx.batch_execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                 version    INTEGER PRIMARY KEY,
                 applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
             )",
        )
        .map_err(backend)?;
        let found = schema_version(&mut tx)?;
        if found > supported {
            return Err(StoreError::SchemaTooNew { found, supported });
        }
        for (version, sql) in (1..=supported).zip(MIGRATIONS).skip(found as usize) {
            tx.batch_execute(sql).map_err(backend)?;
            let version = i32::try_from(version)
                .map_err(|_| StoreError::Corrupt("too many migrations".into()))?;
            tx.execute(
                "INSERT INTO schema_migrations (version) VALUES ($1)",
                &[&version],
            )
            .map_err(backend)?;
        }
        tx.commit().map_err(backend)
    }

    /// Adds an empty project that belongs to no organisation, and returns
    /// its identifier. Nobody reaches such a project through the API: this
    /// is for code that holds the database itself.
    pub fn create_project(&self) -> Result<ProjectId, StoreError> {
        let mut client = self.connect()?;
        let row = client
            .query_one("INSERT INTO projects DEFAULT VALUES RETURNING id", &[])
            .map_err(backend)?;
        Ok(ProjectId(from_db(get(&row, 0)?)?))
    }

    /// Opens one project. The schema must be at the version this build
    /// understands: run [`Database::migrate`] first.
    pub fn open(&self, project: ProjectId) -> Result<PostgresStore, StoreError> {
        let supported = supported_version()?;
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        let has_schema: bool = get(
            &tx.query_one("SELECT to_regclass('schema_migrations') IS NOT NULL", &[])
                .map_err(backend)?,
            0,
        )?;
        if !has_schema {
            return Err(StoreError::Backend(
                "the database has no Tramed schema yet; migrate it first".into(),
            ));
        }
        let found = schema_version(&mut tx)?;
        if found > supported {
            return Err(StoreError::SchemaTooNew { found, supported });
        }
        if found < supported {
            return Err(StoreError::Backend(
                format!(
                    "the database uses schema version {found}, this version of Tramed needs \
                     {supported}; migrate it first"
                )
                .into(),
            ));
        }
        let raw = to_db(project.get())?;
        let known = tx
            .query_opt("SELECT 1 FROM projects WHERE id = $1", &[&raw])
            .map_err(backend)?;
        if known.is_none() {
            return Err(StoreError::NotFound {
                what: "project",
                id: project.get(),
            });
        }
        drop(tx);
        Ok(PostgresStore {
            client: Mutex::new(client),
            project: raw,
        })
    }
}

fn supported_version() -> Result<u32, StoreError> {
    u32::try_from(MIGRATIONS.len()).map_err(|_| StoreError::Corrupt("too many migrations".into()))
}

fn schema_version(tx: &mut Transaction<'_>) -> Result<u32, StoreError> {
    let row = tx
        .query_one(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            &[],
        )
        .map_err(backend)?;
    let found: i32 = get(&row, 0)?;
    u32::try_from(found)
        .map_err(|_| StoreError::Corrupt(format!("schema version {found} is negative")))
}

/// One project in a Postgres database.
pub struct PostgresStore {
    /// The trait reads through `&self` and the client needs `&mut`, so the
    /// connection sits behind a lock. It also makes the store shareable
    /// between threads.
    client: Mutex<Client>,
    project: i64,
}

impl PostgresStore {
    /// Runs a write. The project's row is locked first, so writers to one
    /// project take turns and what is read inside is still true when it is
    /// written. Committed only if `f` succeeds: a refused write stores
    /// nothing.
    fn write<T>(
        &mut self,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let client = self.client.get_mut().map_err(|_| poisoned())?;
        let mut tx = Tx {
            tx: client.transaction().map_err(backend)?,
            project: self.project,
        };
        let project = tx.project;
        tx.one(
            "SELECT 1 FROM projects WHERE id = $1 FOR UPDATE",
            &[&project],
        )?;
        let value = f(&mut tx)?;
        tx.tx.commit().map_err(backend)?;
        Ok(value)
    }

    /// Runs a read on one snapshot of the data, so the parts of an object
    /// loaded by several queries agree with each other.
    fn read<T>(
        &self,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut client = self.client.lock().map_err(|_| poisoned())?;
        let tx = client
            .build_transaction()
            .read_only(true)
            .isolation_level(IsolationLevel::RepeatableRead)
            .start()
            .map_err(backend)?;
        f(&mut Tx {
            tx,
            project: self.project,
        })
    }
}

/// A transaction on one project.
struct Tx<'a> {
    tx: Transaction<'a>,
    project: i64,
}

type Params<'p> = &'p [&'p (dyn ToSql + Sync)];

impl Tx<'_> {
    fn all(&mut self, sql: &str, params: Params<'_>) -> Result<Vec<Row>, StoreError> {
        self.tx.query(sql, params).map_err(backend)
    }

    fn one(&mut self, sql: &str, params: Params<'_>) -> Result<Option<Row>, StoreError> {
        self.tx.query_opt(sql, params).map_err(backend)
    }

    fn run(&mut self, sql: &str, params: Params<'_>) -> Result<(), StoreError> {
        self.tx.execute(sql, params).map(drop).map_err(backend)
    }

    /// The number the next row of `table` gets in this project. Only inside
    /// a write: the lock on the project makes it race-free. Rows are never
    /// deleted, so numbers are never reused.
    fn next_id(&mut self, table: &'static str) -> Result<u64, StoreError> {
        let project = self.project;
        let sql = format!("SELECT COALESCE(MAX(id), 0) + 1 FROM {table} WHERE project = $1");
        let row = self.tx.query_one(&sql, &[&project]).map_err(backend)?;
        from_db(get(&row, 0)?)
    }

    /// Fails with "not found" unless `table` has row `id` in this project.
    fn must_exist(
        &mut self,
        table: &'static str,
        what: &'static str,
        id: u64,
    ) -> Result<(), StoreError> {
        let project = self.project;
        let sql = format!("SELECT 1 FROM {table} WHERE project = $1 AND id = $2");
        match self.one(&sql, &[&project, &to_db(id)?])? {
            Some(_) => Ok(()),
            None => Err(StoreError::NotFound { what, id }),
        }
    }

    /// The row of `actor`, added on first sight.
    fn actor_id(&mut self, actor: &Actor) -> Result<i64, StoreError> {
        let kind = actor_kind_code(actor.kind());
        let name = actor.name();
        self.run(
            "INSERT INTO actors (kind, name) VALUES ($1, $2) ON CONFLICT (kind, name) DO NOTHING",
            &[&kind, &name],
        )?;
        let row = self
            .tx
            .query_one(
                "SELECT id FROM actors WHERE kind = $1 AND name = $2",
                &[&kind, &name],
            )
            .map_err(backend)?;
        get(&row, 0)
    }
}

fn backend(e: postgres::Error) -> StoreError {
    StoreError::Backend(Box::new(e))
}

fn poisoned() -> StoreError {
    StoreError::Backend("the database connection was left in the middle of an operation".into())
}

fn corrupt(e: tramed_core::Error) -> StoreError {
    StoreError::Corrupt(e.to_string())
}

/// Reads one column. A column of an unexpected type is a backend failure,
/// not a panic.
fn get<'r, T: FromSql<'r>>(row: &'r Row, index: usize) -> Result<T, StoreError> {
    row.try_get(index).map_err(backend)
}

fn to_db(id: u64) -> Result<i64, StoreError> {
    i64::try_from(id).map_err(|_| StoreError::Corrupt(format!("identifier {id} is too large")))
}

fn from_db(id: i64) -> Result<u64, StoreError> {
    u64::try_from(id).map_err(|_| StoreError::Corrupt(format!("identifier {id} is negative")))
}

fn actor_kind_code(kind: ActorKind) -> &'static str {
    match kind {
        ActorKind::Person => "person",
        ActorKind::Agent => "agent",
        ActorKind::Integration => "integration",
    }
}

/// Reads an actor from two adjacent columns, kind then name.
fn actor_at(row: &Row, first: usize) -> Result<Actor, StoreError> {
    let kind: String = get(row, first)?;
    let name: String = get(row, first + 1)?;
    let kind = match kind.as_str() {
        "person" => ActorKind::Person,
        "agent" => ActorKind::Agent,
        "integration" => ActorKind::Integration,
        other => {
            return Err(StoreError::Corrupt(format!("unknown actor kind `{other}`")));
        }
    };
    Actor::new(kind, name).map_err(corrupt)
}

impl Store for PostgresStore {
    fn file_signal(&mut self, summary: &str, source: &Actor) -> Result<Signal, StoreError> {
        self.write(|tx| {
            let id = tx.next_id("signals")?;
            let signal = Signal::file(SignalId::new(id), summary, source.clone())?;
            let (project, source) = (tx.project, tx.actor_id(source)?);
            tx.run(
                "INSERT INTO signals (project, id, summary, source) VALUES ($1, $2, $3, $4)",
                &[&project, &to_db(id)?, &signal.summary(), &source],
            )?;
            Ok(signal)
        })
    }

    fn signals(&self) -> Result<Vec<Signal>, StoreError> {
        self.read(|tx| {
            let project = tx.project;
            let rows = tx.all(
                "SELECT s.id, s.summary, a.kind, a.name
                 FROM signals s JOIN actors a ON a.id = s.source
                 WHERE s.project = $1 ORDER BY s.id",
                &[&project],
            )?;
            let mut signals = Vec::with_capacity(rows.len());
            for row in &rows {
                let id = SignalId::new(from_db(get(row, 0)?)?);
                let summary: String = get(row, 1)?;
                signals.push(Signal::file(id, summary, actor_at(row, 2)?).map_err(corrupt)?);
            }
            Ok(signals)
        })
    }

    fn propose_intent(
        &mut self,
        kind: IntentKind,
        title: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        self.write(|tx| intents::propose_intent(tx, kind, title, reason, by))
    }

    fn propose_criterion(
        &mut self,
        intent: IntentId,
        statement: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        self.write(|tx| intents::propose_criterion(tx, intent, statement, by))
    }

    fn approve_intent(&mut self, intent: IntentId, by: &Actor) -> Result<Intent, StoreError> {
        self.write(|tx| intents::approve_intent(tx, intent, by))
    }

    fn intent(&self, id: IntentId) -> Result<Intent, StoreError> {
        self.read(|tx| intents::load_intent(tx, id))
    }

    fn intents(&self) -> Result<Vec<Intent>, StoreError> {
        self.read(intents::intents)
    }

    fn record_decision(
        &mut self,
        title: &str,
        choice: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Decision, StoreError> {
        self.write(|tx| {
            let id = tx.next_id("decisions")?;
            let decision =
                Decision::record(DecisionId::new(id), title, choice, reason, by.clone())?;
            let (project, author) = (tx.project, tx.actor_id(by)?);
            tx.run(
                "INSERT INTO decisions (project, id, title, choice, reason, author)
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[
                    &project,
                    &to_db(id)?,
                    &decision.title(),
                    &decision.choice(),
                    &decision.reason(),
                    &author,
                ],
            )?;
            Ok(decision)
        })
    }

    fn decisions(&self) -> Result<Vec<Decision>, StoreError> {
        self.read(|tx| {
            let project = tx.project;
            let rows = tx.all(
                "SELECT d.id, d.title, d.choice, d.reason, a.kind, a.name
                 FROM decisions d JOIN actors a ON a.id = d.author
                 WHERE d.project = $1 ORDER BY d.id",
                &[&project],
            )?;
            let mut decisions = Vec::with_capacity(rows.len());
            for row in &rows {
                let id = DecisionId::new(from_db(get(row, 0)?)?);
                let (title, choice, reason): (String, String, String) =
                    (get(row, 1)?, get(row, 2)?, get(row, 3)?);
                decisions.push(
                    Decision::record(id, title, choice, reason, actor_at(row, 4)?)
                        .map_err(corrupt)?,
                );
            }
            Ok(decisions)
        })
    }

    fn write_plan(
        &mut self,
        intent: IntentId,
        author: &Actor,
        steps: &[StepDraft],
    ) -> Result<Plan, StoreError> {
        self.write(|tx| work::write_plan(tx, intent, author, steps))
    }

    fn plan(&self, id: PlanId) -> Result<Plan, StoreError> {
        self.read(|tx| work::load_plan(tx, id))
    }

    fn plans_for(&self, intent: IntentId) -> Result<Vec<Plan>, StoreError> {
        self.read(|tx| work::plans_for(tx, intent))
    }

    fn start_run(
        &mut self,
        author: &Actor,
        branch: Option<&str>,
        session: Option<&str>,
    ) -> Result<Run, StoreError> {
        self.write(|tx| work::start_run(tx, author, branch, session))
    }

    fn assign_run(
        &mut self,
        run: RunId,
        intent: IntentId,
        step: Option<StepId>,
    ) -> Result<Run, StoreError> {
        self.write(|tx| work::assign_run(tx, run, intent, step))
    }

    fn end_run(&mut self, run: RunId, reason: &str) -> Result<Run, StoreError> {
        self.write(|tx| work::end_run(tx, run, reason))
    }

    fn resume_run(&mut self, run: RunId) -> Result<Run, StoreError> {
        self.write(|tx| work::resume_run(tx, run))
    }

    fn run_for_session(&self, session: &str) -> Result<Option<Run>, StoreError> {
        self.read(|tx| work::run_for_session(tx, session))
    }

    fn run(&self, id: RunId) -> Result<Run, StoreError> {
        self.read(|tx| work::load_run(tx, id))
    }

    fn runs(&self) -> Result<Vec<Run>, StoreError> {
        self.read(work::runs)
    }

    fn attach_proof(&mut self, proposal: ProofProposal) -> Result<Proof, StoreError> {
        self.write(|tx| proofs::attach_proof(tx, proposal))
    }

    fn raise_proof(
        &mut self,
        proof: ProofId,
        evidence: Evidence,
        by: &Actor,
    ) -> Result<Proof, StoreError> {
        self.write(|tx| proofs::raise_proof(tx, proof, evidence, by))
    }

    fn proof(&self, id: ProofId) -> Result<Proof, StoreError> {
        self.read(|tx| proofs::load_proof(tx, id))
    }

    fn proofs_for(&self, criterion: CriterionId) -> Result<Vec<Proof>, StoreError> {
        self.read(|tx| proofs::proofs_for(tx, criterion))
    }
}
