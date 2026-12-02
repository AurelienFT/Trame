//! SQLite backend: one file, WAL mode, safe for several processes writing
//! at once (CLI, MCP server, hooks) without a daemon.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};

use super::{StepDraft, Store, StoreError};

mod archive;
mod proofs;
mod work;
use crate::{
    Actor, ActorKind, CriterionId, Decision, DecisionId, Evidence, Intent, IntentId, IntentKind,
    Plan, PlanId, Proof, ProofId, ProofProposal, Run, RunId, Signal, SignalId, StepId,
};

/// Migrations, in order. Entry `n` brings the schema to version `n + 1`.
/// Never edit a released entry: add a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("schema/0001_init.sql"),
    include_str!("schema/0002_plans_runs_proofs.sql"),
    include_str!("schema/0003_proof_paths.sql"),
    include_str!("schema/0004_run_events.sql"),
    include_str!("schema/0005_intent_kind_chore.sql"),
];

/// How long a writer waits for another process to finish before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Backend(Box::new(e))
    }
}

/// Project state in a SQLite database.
#[derive(Debug)]
pub struct SqliteStore {
    conn: Connection,
}

impl SqliteStore {
    /// Opens the database at `path`, creating it and bringing its schema up
    /// to date if needed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::prepare(Connection::open(path)?)
    }

    /// Opens a private in-memory database, for tests.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut conn: Connection) -> Result<Self, StoreError> {
        // Set the timeout first: switching to WAL and migrating both take
        // locks that another process may hold.
        conn.busy_timeout(BUSY_TIMEOUT)?;
        set_wal(&conn)?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // A migration that rebuilds a table needs foreign keys off while it
        // runs. `migrate` checks them all before committing.
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        migrate(&mut conn)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Self { conn })
    }
}

/// Switches the database to WAL mode. The mode is stored in the file, so
/// this only changes something the first time.
///
/// SQLite does not wait on the busy timeout for this particular change: when
/// several processes open a fresh database at once, all but one get "busy"
/// immediately. So retry here, for as long as a writer would wait.
fn set_wal(conn: &Connection) -> Result<(), StoreError> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    let mut pause = Duration::from_millis(1);
    loop {
        // In-memory databases report "memory" here; that is expected.
        match conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(())) {
            Err(e) if is_busy(&e) && Instant::now() < deadline => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(50));
            }
            other => return Ok(other?),
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

impl SqliteStore {
    /// Starts a write: takes the write lock now, so what is read inside is
    /// still true when it is written.
    fn write(&mut self) -> Result<rusqlite::Transaction<'_>, StoreError> {
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }
}

fn schema_version(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let supported = u32::try_from(MIGRATIONS.len())
        .map_err(|_| StoreError::Corrupt("too many migrations".into()))?;
    // Take the write lock before reading the version, so two processes
    // opening a fresh database do not both apply the same migration.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = schema_version(&tx)?;
    if found > supported {
        return Err(StoreError::SchemaTooNew { found, supported });
    }
    for (version, sql) in (1..=supported).zip(MIGRATIONS).skip(found as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
    }
    if found < supported {
        // Foreign keys were off while migrating: make sure every reference
        // still points at a row before keeping the result.
        let broken: Option<String> = tx
            .query_row(
                "SELECT \"table\" FROM pragma_foreign_key_check LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(table) = broken {
            return Err(StoreError::Corrupt(format!(
                "the schema upgrade would leave `{table}` pointing at missing rows; nothing was changed"
            )));
        }
    }
    tx.commit()?;
    Ok(())
}

fn to_db(id: u64) -> Result<i64, StoreError> {
    i64::try_from(id).map_err(|_| StoreError::Corrupt(format!("identifier {id} is too large")))
}

fn from_db(id: i64) -> Result<u64, StoreError> {
    u64::try_from(id).map_err(|_| StoreError::Corrupt(format!("identifier {id} is negative")))
}

/// The identifier the next row of `table` gets. Call inside an immediate
/// transaction: the write lock makes it race-free. Rows are never deleted,
/// so identifiers are never reused.
fn next_id(conn: &Connection, table: &'static str) -> Result<u64, StoreError> {
    let sql = format!("SELECT COALESCE(MAX(id), 0) + 1 FROM {table}");
    from_db(conn.query_row(&sql, [], |row| row.get(0))?)
}

fn actor_kind_code(kind: ActorKind) -> &'static str {
    match kind {
        ActorKind::Person => "person",
        ActorKind::Agent => "agent",
        ActorKind::Integration => "integration",
    }
}

fn intent_kind_code(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::Feature => "feature",
        IntentKind::Fix => "fix",
        IntentKind::Chore => "chore",
    }
}

fn intent_kind_from(kind: &str) -> Result<IntentKind, StoreError> {
    match kind {
        "feature" => Ok(IntentKind::Feature),
        "fix" => Ok(IntentKind::Fix),
        "chore" => Ok(IntentKind::Chore),
        other => Err(StoreError::Corrupt(format!(
            "unknown intent kind `{other}`"
        ))),
    }
}

fn actor_from(kind: &str, name: String) -> Result<Actor, StoreError> {
    let kind = match kind {
        "person" => ActorKind::Person,
        "agent" => ActorKind::Agent,
        "integration" => ActorKind::Integration,
        other => return Err(StoreError::Corrupt(format!("unknown actor kind `{other}`"))),
    };
    Actor::new(kind, name).map_err(corrupt)
}

/// A domain rule refused data read back from the database.
fn corrupt(e: crate::Error) -> StoreError {
    StoreError::Corrupt(e.to_string())
}

/// Returns the row id of `actor`, adding it on first sight.
fn actor_id(conn: &Connection, actor: &Actor) -> Result<i64, StoreError> {
    let kind = actor_kind_code(actor.kind());
    conn.execute(
        "INSERT OR IGNORE INTO actors (kind, name) VALUES (?1, ?2)",
        params![kind, actor.name()],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM actors WHERE kind = ?1 AND name = ?2",
        params![kind, actor.name()],
        |row| row.get(0),
    )?)
}

/// Reads `(kind, name)` of an actor from two adjacent columns.
fn actor_columns(row: &Row<'_>, first: usize) -> rusqlite::Result<(String, String)> {
    Ok((row.get(first)?, row.get(first + 1)?))
}

/// Rebuilds an intent by replaying its facts through the domain type, so a
/// loaded intent has passed the same rules as a new one.
fn load_intent(conn: &Connection, id: IntentId) -> Result<Intent, StoreError> {
    let raw = to_db(id.get())?;
    let head = conn
        .query_row(
            "SELECT i.kind, i.title, i.reason, a.kind, a.name
             FROM intents i JOIN actors a ON a.id = i.proposed_by
             WHERE i.id = ?1",
            [raw],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    actor_columns(row, 3)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, title, reason, (actor_kind, actor_name))) = head else {
        return Err(StoreError::NotFound {
            what: "intent",
            id: id.get(),
        });
    };
    let kind = intent_kind_from(&kind)?;
    let proposed_by = actor_from(&actor_kind, actor_name)?;
    let mut intent = Intent::propose(id, kind, title, reason, proposed_by).map_err(corrupt)?;

    let approval = conn
        .query_row(
            "SELECT p.last_criterion, a.kind, a.name
             FROM intent_approvals p JOIN actors a ON a.id = p.approved_by
             WHERE p.intent = ?1 ORDER BY p.id DESC LIMIT 1",
            [raw],
            |row| Ok((row.get::<_, i64>(0)?, actor_columns(row, 1)?)),
        )
        .optional()?;
    let mut approval = match approval {
        Some((last, (kind, name))) => Some((from_db(last)?, actor_from(&kind, name)?)),
        None => None,
    };

    let mut stmt = conn.prepare(
        "SELECT c.id, c.statement, a.kind, a.name
         FROM criteria c JOIN actors a ON a.id = c.proposed_by
         WHERE c.intent = ?1 ORDER BY c.id",
    )?;
    let rows = stmt.query_map([raw], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            actor_columns(row, 2)?,
        ))
    })?;
    for row in rows {
        let (criterion, statement, (kind, name)) = row?;
        let criterion = from_db(criterion)?;
        // The latest approval was given once this criterion existed.
        if let Some((_, by)) = approval.take_if(|(last, _)| *last < criterion) {
            intent.approve(&by).map_err(corrupt)?;
        }
        intent
            .propose_criterion(
                CriterionId::new(criterion),
                statement,
                actor_from(&kind, name)?,
            )
            .map_err(corrupt)?;
    }
    if let Some((_, by)) = approval {
        intent.approve(&by).map_err(corrupt)?;
    }
    Ok(intent)
}

impl Store for SqliteStore {
    fn file_signal(&mut self, summary: &str, source: &Actor) -> Result<Signal, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = next_id(&tx, "signals")?;
        let signal = Signal::file(SignalId::new(id), summary, source.clone())?;
        tx.execute(
            "INSERT INTO signals (id, summary, source) VALUES (?1, ?2, ?3)",
            params![to_db(id)?, signal.summary(), actor_id(&tx, source)?],
        )?;
        tx.commit()?;
        Ok(signal)
    }

    fn signals(&self) -> Result<Vec<Signal>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.summary, a.kind, a.name
             FROM signals s JOIN actors a ON a.id = s.source ORDER BY s.id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                actor_columns(row, 2)?,
            ))
        })?;
        let mut signals = Vec::new();
        for row in rows {
            let (id, summary, (kind, name)) = row?;
            let id = SignalId::new(from_db(id)?);
            signals.push(Signal::file(id, summary, actor_from(&kind, name)?).map_err(corrupt)?);
        }
        Ok(signals)
    }

    fn propose_intent(
        &mut self,
        kind: IntentKind,
        title: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = next_id(&tx, "intents")?;
        let intent = Intent::propose(IntentId::new(id), kind, title, reason, by.clone())?;
        tx.execute(
            "INSERT INTO intents (id, kind, title, reason, proposed_by)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                to_db(id)?,
                intent_kind_code(kind),
                intent.title(),
                intent.reason(),
                actor_id(&tx, by)?
            ],
        )?;
        tx.commit()?;
        Ok(intent)
    }

    fn propose_criterion(
        &mut self,
        intent: IntentId,
        statement: &str,
        by: &Actor,
    ) -> Result<Intent, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut loaded = load_intent(&tx, intent)?;
        let id = next_id(&tx, "criteria")?;
        loaded.propose_criterion(CriterionId::new(id), statement, by.clone())?;
        let stored = loaded
            .criteria()
            .last()
            .map_or(statement, |c| c.statement());
        tx.execute(
            "INSERT INTO criteria (id, intent, statement, proposed_by) VALUES (?1, ?2, ?3, ?4)",
            params![to_db(id)?, to_db(intent.get())?, stored, actor_id(&tx, by)?],
        )?;
        tx.commit()?;
        Ok(loaded)
    }

    fn approve_intent(&mut self, intent: IntentId, by: &Actor) -> Result<Intent, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut loaded = load_intent(&tx, intent)?;
        loaded.approve(by)?;
        // `approve` refuses an intent without criteria, so there is a last one.
        let Some(last) = loaded.criteria().last() else {
            return Err(StoreError::Corrupt(
                "approved intent has no criteria".into(),
            ));
        };
        tx.execute(
            "INSERT INTO intent_approvals (intent, last_criterion, approved_by)
             VALUES (?1, ?2, ?3)",
            params![
                to_db(intent.get())?,
                to_db(last.id().get())?,
                actor_id(&tx, by)?
            ],
        )?;
        tx.commit()?;
        Ok(loaded)
    }

    fn intent(&self, id: IntentId) -> Result<Intent, StoreError> {
        // One read transaction, so the intent, its criteria and its approval
        // come from the same snapshot.
        let tx = self.conn.unchecked_transaction()?;
        load_intent(&tx, id)
    }

    fn intents(&self) -> Result<Vec<Intent>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ids: Vec<i64> = tx
            .prepare("SELECT id FROM intents ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.into_iter()
            .map(|id| load_intent(&tx, IntentId::new(from_db(id)?)))
            .collect()
    }

    fn record_decision(
        &mut self,
        title: &str,
        choice: &str,
        reason: &str,
        by: &Actor,
    ) -> Result<Decision, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = next_id(&tx, "decisions")?;
        let decision = Decision::record(DecisionId::new(id), title, choice, reason, by.clone())?;
        tx.execute(
            "INSERT INTO decisions (id, title, choice, reason, author)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                to_db(id)?,
                decision.title(),
                decision.choice(),
                decision.reason(),
                actor_id(&tx, by)?
            ],
        )?;
        tx.commit()?;
        Ok(decision)
    }

    fn decisions(&self) -> Result<Vec<Decision>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id, d.title, d.choice, d.reason, a.kind, a.name
             FROM decisions d JOIN actors a ON a.id = d.author ORDER BY d.id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                actor_columns(row, 4)?,
            ))
        })?;
        let mut decisions = Vec::new();
        for row in rows {
            let (id, title, choice, reason, (kind, name)) = row?;
            let id = DecisionId::new(from_db(id)?);
            let author = actor_from(&kind, name)?;
            decisions.push(Decision::record(id, title, choice, reason, author).map_err(corrupt)?);
        }
        Ok(decisions)
    }

    fn write_plan(
        &mut self,
        intent: IntentId,
        author: &Actor,
        steps: &[StepDraft],
    ) -> Result<Plan, StoreError> {
        let tx = self.write()?;
        let plan = work::write_plan(&tx, intent, author, steps)?;
        tx.commit()?;
        Ok(plan)
    }

    fn plan(&self, id: PlanId) -> Result<Plan, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        work::load_plan(&tx, id)
    }

    fn plans_for(&self, intent: IntentId) -> Result<Vec<Plan>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        work::plans_for(&tx, intent)
    }

    fn start_run(
        &mut self,
        author: &Actor,
        branch: Option<&str>,
        session: Option<&str>,
    ) -> Result<Run, StoreError> {
        let tx = self.write()?;
        let run = work::start_run(&tx, author, branch, session)?;
        tx.commit()?;
        Ok(run)
    }

    fn assign_run(
        &mut self,
        run: RunId,
        intent: IntentId,
        step: Option<StepId>,
    ) -> Result<Run, StoreError> {
        let tx = self.write()?;
        let run = work::assign_run(&tx, run, intent, step)?;
        tx.commit()?;
        Ok(run)
    }

    fn end_run(&mut self, run: RunId, reason: &str) -> Result<Run, StoreError> {
        let tx = self.write()?;
        let run = work::end_run(&tx, run, reason)?;
        tx.commit()?;
        Ok(run)
    }

    fn resume_run(&mut self, run: RunId) -> Result<Run, StoreError> {
        let tx = self.write()?;
        let run = work::resume_run(&tx, run)?;
        tx.commit()?;
        Ok(run)
    }

    fn run_for_session(&self, session: &str) -> Result<Option<Run>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        work::run_for_session(&tx, session)
    }

    fn run(&self, id: RunId) -> Result<Run, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        work::load_run(&tx, id)
    }

    fn runs(&self) -> Result<Vec<Run>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        work::runs(&tx)
    }

    fn attach_proof(&mut self, proposal: ProofProposal) -> Result<Proof, StoreError> {
        let tx = self.write()?;
        let proof = proofs::attach_proof(&tx, proposal)?;
        tx.commit()?;
        Ok(proof)
    }

    fn raise_proof(
        &mut self,
        proof: ProofId,
        evidence: Evidence,
        by: &Actor,
    ) -> Result<Proof, StoreError> {
        let tx = self.write()?;
        let proof = proofs::raise_proof(&tx, proof, evidence, by)?;
        tx.commit()?;
        Ok(proof)
    }

    fn proof(&self, id: ProofId) -> Result<Proof, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        proofs::load_proof(&tx, id)
    }

    fn proofs_for(&self, criterion: CriterionId) -> Result<Vec<Proof>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        proofs::proofs_for(&tx, criterion)
    }
}

#[cfg(test)]
mod tests;
