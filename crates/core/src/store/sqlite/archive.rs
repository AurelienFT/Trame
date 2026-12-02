//! Taking a whole project out of a SQLite database, and putting one in.

use rusqlite::{Connection, OptionalExtension, params};

use super::proofs::load_proof;
use super::work::{load_plan, load_run};
use super::{SqliteStore, from_db, load_intent, to_db};
use crate::archive::{
    Archive, AssignmentRow, CriterionRow, DecisionRow, EvidenceRow, IntentRow, PlanRow, ProofRow,
    RunEventRow, RunRow, SignalRow, StepRow, Who,
};
use crate::store::StoreError;
use crate::{IntentId, Moment, PlanId, ProofId, RunId};

/// A stored date as seconds since 1970.
const SECONDS: &str = "CAST(strftime('%s', recorded_at) AS INTEGER)";
/// Seconds since 1970 as a stored date.
const STORED: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', ?, 'unixepoch')";

/// Every table that holds facts.
const TABLES: [&str; 15] = [
    "actors",
    "signals",
    "intents",
    "criteria",
    "intent_approvals",
    "decisions",
    "plans",
    "steps",
    "step_dependencies",
    "runs",
    "run_assignments",
    "run_events",
    "proofs",
    "proof_evidence",
    "proof_paths",
];

impl SqliteStore {
    /// Everything this database records, except approvals: see
    /// [`crate::archive`].
    pub fn archive(&self) -> Result<Archive, StoreError> {
        // One read transaction, so the lists agree with each other.
        let tx = self.conn.unchecked_transaction()?;
        Ok(Archive {
            signals: signals(&tx)?,
            intents: intents(&tx)?,
            decisions: decisions(&tx)?,
            plans: plans(&tx)?,
            runs: runs(&tx)?,
            proofs: proofs(&tx)?,
        })
    }

    /// Puts an archive into this database, which must hold nothing yet.
    /// Each fact keeps its number, its author and its date. Every object is
    /// read back through the domain types before anything is kept: an
    /// archive that breaks a rule is refused whole, as
    /// [`StoreError::Corrupt`].
    pub fn restore(&mut self, archive: &Archive) -> Result<(), StoreError> {
        let tx = self.write()?;
        for table in TABLES {
            let rows: i64 =
                tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
            if rows > 0 {
                return Err(StoreError::Backend(
                    "an archive only goes into an empty project".into(),
                ));
            }
        }
        insert(&tx, archive).map_err(refused)?;
        for intent in &archive.intents {
            load_intent(&tx, IntentId::new(intent.id))?;
        }
        for plan in &archive.plans {
            load_plan(&tx, PlanId::new(plan.id))?;
        }
        for run in &archive.runs {
            load_run(&tx, RunId::new(run.id))?;
        }
        for proof in &archive.proofs {
            load_proof(&tx, ProofId::new(proof.id))?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// What the schema refuses is the archive's fault, not the database's.
fn refused(error: StoreError) -> StoreError {
    match error {
        StoreError::Backend(e)
            if e.downcast_ref::<rusqlite::Error>().is_some_and(|e| {
                e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
            }) =>
        {
            StoreError::Corrupt(format!("the archive breaks a rule: {e}"))
        }
        other => other,
    }
}

fn moment(seconds: i64) -> Result<Moment, StoreError> {
    Ok(Moment::from_unix_seconds(from_db(seconds)?))
}

fn seconds(moment: Moment) -> Result<i64, StoreError> {
    to_db(moment.unix_seconds())
}

fn who(conn: &Connection, id: i64) -> Result<Who, StoreError> {
    Ok(
        conn.query_row("SELECT kind, name FROM actors WHERE id = ?1", [id], |row| {
            Ok(Who {
                kind: row.get(0)?,
                name: row.get(1)?,
            })
        })?,
    )
}

fn signals(conn: &Connection) -> Result<Vec<SignalRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, summary, source, {SECONDS} FROM signals ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, summary, source, at) = row?;
        all.push(SignalRow {
            id: from_db(id)?,
            summary,
            source: who(conn, source)?,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

fn intents(conn: &Connection) -> Result<Vec<IntentRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, kind, title, reason, proposed_by, {SECONDS} FROM intents ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, kind, title, reason, proposed_by, at) = row?;
        all.push(IntentRow {
            id: from_db(id)?,
            kind,
            title,
            reason,
            proposed_by: who(conn, proposed_by)?,
            recorded_at: moment(at)?,
            criteria: criteria(conn, id)?,
        });
    }
    Ok(all)
}

fn criteria(conn: &Connection, intent: i64) -> Result<Vec<CriterionRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, statement, proposed_by, {SECONDS} FROM criteria WHERE intent = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([intent], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, statement, proposed_by, at) = row?;
        all.push(CriterionRow {
            id: from_db(id)?,
            statement,
            proposed_by: who(conn, proposed_by)?,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

fn decisions(conn: &Connection) -> Result<Vec<DecisionRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, title, choice, reason, author, {SECONDS} FROM decisions ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, title, choice, reason, author, at) = row?;
        all.push(DecisionRow {
            id: from_db(id)?,
            title,
            choice,
            reason,
            author: who(conn, author)?,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

fn plans(conn: &Connection) -> Result<Vec<PlanRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, intent, author, {SECONDS} FROM plans ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, intent, author, at) = row?;
        all.push(PlanRow {
            id: from_db(id)?,
            intent: from_db(intent)?,
            author: who(conn, author)?,
            recorded_at: moment(at)?,
            steps: steps(conn, id)?,
        });
    }
    Ok(all)
}

fn steps(conn: &Connection, plan: i64) -> Result<Vec<StepRow>, StoreError> {
    let mut dependencies = conn
        .prepare("SELECT depends_on FROM step_dependencies WHERE step = ?1 ORDER BY depends_on")?;
    let mut stmt =
        conn.prepare("SELECT id, position, title FROM steps WHERE plan = ?1 ORDER BY position")?;
    let rows = stmt.query_map([plan], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, u32>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, position, title) = row?;
        let mut depends_on = Vec::new();
        for dependency in dependencies.query_map([id], |r| r.get::<_, i64>(0))? {
            depends_on.push(from_db(dependency?)?);
        }
        all.push(StepRow {
            id: from_db(id)?,
            position,
            title,
            depends_on,
        });
    }
    Ok(all)
}

fn runs(conn: &Connection) -> Result<Vec<RunRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, author, branch, session, {SECONDS} FROM runs ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, author, branch, session, at) = row?;
        all.push(RunRow {
            id: from_db(id)?,
            author: who(conn, author)?,
            branch,
            session,
            recorded_at: moment(at)?,
            assignments: assignments(conn, id)?,
            events: events(conn, id)?,
        });
    }
    Ok(all)
}

fn assignments(conn: &Connection, run: i64) -> Result<Vec<AssignmentRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT intent, step, {SECONDS} FROM run_assignments WHERE run = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([run], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (intent, step, at) = row?;
        all.push(AssignmentRow {
            intent: from_db(intent)?,
            step: step.map(from_db).transpose()?,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

fn events(conn: &Connection, run: i64) -> Result<Vec<RunEventRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT kind, reason, {SECONDS} FROM run_events WHERE run = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([run], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (kind, reason, at) = row?;
        all.push(RunEventRow {
            kind,
            reason,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

fn proofs(conn: &Connection) -> Result<Vec<ProofRow>, StoreError> {
    let mut paths = conn.prepare("SELECT path FROM proof_paths WHERE proof = ?1 ORDER BY path")?;
    let mut stmt = conn.prepare(&format!(
        "SELECT id, criterion, commit_sha, verdict, claimed_level, author, {SECONDS}
         FROM proofs ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, criterion, commit, verdict, claimed_level, author, at) = row?;
        let paths = paths
            .query_map([id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        all.push(ProofRow {
            id: from_db(id)?,
            criterion: from_db(criterion)?,
            commit,
            verdict,
            claimed_level,
            author: who(conn, author)?,
            recorded_at: moment(at)?,
            evidence: evidence(conn, id)?,
            paths,
        });
    }
    Ok(all)
}

fn evidence(conn: &Connection, proof: i64) -> Result<Vec<EvidenceRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT kind, detail, location, added_by, {SECONDS}
         FROM proof_evidence WHERE proof = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([proof], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (kind, detail, location, added_by, at) = row?;
        all.push(EvidenceRow {
            kind,
            detail,
            location,
            added_by: who(conn, added_by)?,
            recorded_at: moment(at)?,
        });
    }
    Ok(all)
}

/// The row of `who`, added on first sight.
fn actor(conn: &Connection, who: &Who) -> Result<i64, StoreError> {
    // `OR IGNORE` also skips a row the schema refuses (a kind it does not
    // know, an empty name) without an error: the row is then not there.
    conn.execute(
        "INSERT OR IGNORE INTO actors (kind, name) VALUES (?1, ?2)",
        params![who.kind, who.name],
    )?;
    conn.query_row(
        "SELECT id FROM actors WHERE kind = ?1 AND name = ?2",
        params![who.kind, who.name],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| {
        StoreError::Corrupt(format!(
            "the archive breaks a rule: `{}` named `{}` cannot be an author",
            who.kind, who.name
        ))
    })
}

fn insert(conn: &Connection, archive: &Archive) -> Result<(), StoreError> {
    for signal in &archive.signals {
        conn.execute(
            &format!(
                "INSERT INTO signals (id, summary, source, recorded_at) VALUES (?, ?, ?, {STORED})"
            ),
            params![
                to_db(signal.id)?,
                signal.summary,
                actor(conn, &signal.source)?,
                seconds(signal.recorded_at)?
            ],
        )?;
    }
    for intent in &archive.intents {
        conn.execute(
            &format!(
                "INSERT INTO intents (id, kind, title, reason, proposed_by, recorded_at)
                 VALUES (?, ?, ?, ?, ?, {STORED})"
            ),
            params![
                to_db(intent.id)?,
                intent.kind,
                intent.title,
                intent.reason,
                actor(conn, &intent.proposed_by)?,
                seconds(intent.recorded_at)?
            ],
        )?;
        for criterion in &intent.criteria {
            conn.execute(
                &format!(
                    "INSERT INTO criteria (id, intent, statement, proposed_by, recorded_at)
                     VALUES (?, ?, ?, ?, {STORED})"
                ),
                params![
                    to_db(criterion.id)?,
                    to_db(intent.id)?,
                    criterion.statement,
                    actor(conn, &criterion.proposed_by)?,
                    seconds(criterion.recorded_at)?
                ],
            )?;
        }
    }
    for decision in &archive.decisions {
        conn.execute(
            &format!(
                "INSERT INTO decisions (id, title, choice, reason, author, recorded_at)
                 VALUES (?, ?, ?, ?, ?, {STORED})"
            ),
            params![
                to_db(decision.id)?,
                decision.title,
                decision.choice,
                decision.reason,
                actor(conn, &decision.author)?,
                seconds(decision.recorded_at)?
            ],
        )?;
    }
    for plan in &archive.plans {
        conn.execute(
            &format!(
                "INSERT INTO plans (id, intent, author, recorded_at) VALUES (?, ?, ?, {STORED})"
            ),
            params![
                to_db(plan.id)?,
                to_db(plan.intent)?,
                actor(conn, &plan.author)?,
                seconds(plan.recorded_at)?
            ],
        )?;
        for step in &plan.steps {
            conn.execute(
                "INSERT INTO steps (id, plan, position, title) VALUES (?, ?, ?, ?)",
                params![to_db(step.id)?, to_db(plan.id)?, step.position, step.title],
            )?;
        }
        for step in &plan.steps {
            for dependency in &step.depends_on {
                conn.execute(
                    "INSERT INTO step_dependencies (step, depends_on) VALUES (?, ?)",
                    params![to_db(step.id)?, to_db(*dependency)?],
                )?;
            }
        }
    }
    for run in &archive.runs {
        conn.execute(
            &format!(
                "INSERT INTO runs (id, author, branch, session, recorded_at)
                 VALUES (?, ?, ?, ?, {STORED})"
            ),
            params![
                to_db(run.id)?,
                actor(conn, &run.author)?,
                run.branch,
                run.session,
                seconds(run.recorded_at)?
            ],
        )?;
        for assignment in &run.assignments {
            conn.execute(
                &format!(
                    "INSERT INTO run_assignments (run, intent, step, recorded_at)
                     VALUES (?, ?, ?, {STORED})"
                ),
                params![
                    to_db(run.id)?,
                    to_db(assignment.intent)?,
                    assignment.step.map(to_db).transpose()?,
                    seconds(assignment.recorded_at)?
                ],
            )?;
        }
        for event in &run.events {
            conn.execute(
                &format!(
                    "INSERT INTO run_events (run, kind, reason, recorded_at)
                     VALUES (?, ?, ?, {STORED})"
                ),
                params![
                    to_db(run.id)?,
                    event.kind,
                    event.reason,
                    seconds(event.recorded_at)?
                ],
            )?;
        }
    }
    for proof in &archive.proofs {
        conn.execute(
            &format!(
                "INSERT INTO proofs
                     (id, criterion, commit_sha, verdict, claimed_level, author, recorded_at)
                 VALUES (?, ?, ?, ?, ?, ?, {STORED})"
            ),
            params![
                to_db(proof.id)?,
                to_db(proof.criterion)?,
                proof.commit,
                proof.verdict,
                proof.claimed_level,
                actor(conn, &proof.author)?,
                seconds(proof.recorded_at)?
            ],
        )?;
        for evidence in &proof.evidence {
            conn.execute(
                &format!(
                    "INSERT INTO proof_evidence
                         (proof, kind, detail, location, added_by, recorded_at)
                     VALUES (?, ?, ?, ?, ?, {STORED})"
                ),
                params![
                    to_db(proof.id)?,
                    evidence.kind,
                    evidence.detail,
                    evidence.location,
                    actor(conn, &evidence.added_by)?,
                    seconds(evidence.recorded_at)?
                ],
            )?;
        }
        for path in &proof.paths {
            conn.execute(
                "INSERT INTO proof_paths (proof, path) VALUES (?, ?)",
                params![to_db(proof.id)?, path],
            )?;
        }
    }
    Ok(())
}
