//! Plans and runs.

use rusqlite::{Connection, OptionalExtension, params};

use super::{actor_columns, actor_from, actor_id, corrupt, from_db, next_id, to_db};
use crate::store::{StepDraft, StoreError};
use crate::{Actor, Error, IntentId, Plan, PlanId, Run, RunId, Step, StepId};

/// Fails with `NotFound` unless `table` has a row with this identifier.
pub(super) fn must_exist(
    conn: &Connection,
    table: &'static str,
    what: &'static str,
    id: u64,
) -> Result<(), StoreError> {
    let sql = format!("SELECT 1 FROM {table} WHERE id = ?1");
    let found: Option<i64> = conn
        .query_row(&sql, [to_db(id)?], |r| r.get(0))
        .optional()?;
    found.map(drop).ok_or(StoreError::NotFound { what, id })
}

pub(super) fn write_plan(
    conn: &Connection,
    intent: IntentId,
    author: &Actor,
    drafts: &[StepDraft],
) -> Result<Plan, StoreError> {
    must_exist(conn, "intents", "intent", intent.get())?;
    let plan_id = next_id(conn, "plans")?;
    let first_step = next_id(conn, "steps")?;
    let ids: Vec<StepId> = (first_step..).take(drafts.len()).map(StepId::new).collect();

    let mut steps = Vec::with_capacity(drafts.len());
    for (position, (draft, id)) in drafts.iter().zip(&ids).enumerate() {
        let mut depends_on = Vec::new();
        for &dependency in &draft.depends_on {
            let Some(dep) = ids.get(dependency) else {
                return Err(Error::UnknownStepPosition {
                    step: position,
                    dependency,
                }
                .into());
            };
            depends_on.push(*dep);
        }
        // Stored as a set: same order whether just written or loaded.
        depends_on.sort();
        depends_on.dedup();
        steps.push(Step::new(*id, draft.title.as_str(), depends_on)?);
    }
    let plan = Plan::new(PlanId::new(plan_id), intent, author.clone(), steps)?;

    conn.execute(
        "INSERT INTO plans (id, intent, author) VALUES (?1, ?2, ?3)",
        params![
            to_db(plan_id)?,
            to_db(intent.get())?,
            actor_id(conn, author)?
        ],
    )?;
    for (position, step) in plan.steps().iter().enumerate() {
        conn.execute(
            "INSERT INTO steps (id, plan, position, title) VALUES (?1, ?2, ?3, ?4)",
            params![
                to_db(step.id().get())?,
                to_db(plan_id)?,
                to_db(position as u64)?,
                step.title()
            ],
        )?;
    }
    for step in plan.steps() {
        for dependency in step.depends_on() {
            conn.execute(
                "INSERT INTO step_dependencies (step, depends_on) VALUES (?1, ?2)",
                params![to_db(step.id().get())?, to_db(dependency.get())?],
            )?;
        }
    }
    Ok(plan)
}

pub(super) fn load_plan(conn: &Connection, id: PlanId) -> Result<Plan, StoreError> {
    let raw = to_db(id.get())?;
    let head = conn
        .query_row(
            "SELECT p.intent, a.kind, a.name
             FROM plans p JOIN actors a ON a.id = p.author WHERE p.id = ?1",
            [raw],
            |row| Ok((row.get::<_, i64>(0)?, actor_columns(row, 1)?)),
        )
        .optional()?;
    let Some((intent, (kind, name))) = head else {
        return Err(StoreError::NotFound {
            what: "plan",
            id: id.get(),
        });
    };

    let mut by_step = conn
        .prepare("SELECT depends_on FROM step_dependencies WHERE step = ?1 ORDER BY depends_on")?;
    let mut stmt = conn.prepare("SELECT id, title FROM steps WHERE plan = ?1 ORDER BY position")?;
    let rows = stmt.query_map([raw], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut steps = Vec::new();
    for row in rows {
        let (step, title) = row?;
        let mut depends_on = Vec::new();
        for dependency in by_step.query_map([step], |r| r.get::<_, i64>(0))? {
            depends_on.push(StepId::new(from_db(dependency?)?));
        }
        steps.push(Step::new(StepId::new(from_db(step)?), title, depends_on).map_err(corrupt)?);
    }
    Plan::new(
        id,
        IntentId::new(from_db(intent)?),
        actor_from(&kind, name)?,
        steps,
    )
    .map_err(corrupt)
}

pub(super) fn plans_for(conn: &Connection, intent: IntentId) -> Result<Vec<Plan>, StoreError> {
    must_exist(conn, "intents", "intent", intent.get())?;
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM plans WHERE intent = ?1 ORDER BY id")?
        .query_map([to_db(intent.get())?], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    ids.into_iter()
        .map(|id| load_plan(conn, PlanId::new(from_db(id)?)))
        .collect()
}

pub(super) fn start_run(
    conn: &Connection,
    author: &Actor,
    branch: Option<&str>,
    session: Option<&str>,
) -> Result<Run, StoreError> {
    let id = next_id(conn, "runs")?;
    let mut run = Run::start(RunId::new(id), author.clone());
    if let Some(branch) = branch {
        run = run.on_branch(branch)?;
    }
    if let Some(session) = session {
        run = run.in_session(session)?;
    }
    conn.execute(
        "INSERT INTO runs (id, author, branch, session) VALUES (?1, ?2, ?3, ?4)",
        params![
            to_db(id)?,
            actor_id(conn, author)?,
            run.branch(),
            run.session()
        ],
    )?;
    Ok(run)
}

pub(super) fn assign_run(
    conn: &Connection,
    run: RunId,
    intent: IntentId,
    step: Option<StepId>,
) -> Result<Run, StoreError> {
    let loaded = load_run(conn, run)?;
    must_exist(conn, "intents", "intent", intent.get())?;
    if let Some(step) = step {
        let owner: Option<i64> = conn
            .query_row(
                "SELECT p.intent FROM steps s JOIN plans p ON p.id = s.plan WHERE s.id = ?1",
                [to_db(step.get())?],
                |row| row.get(0),
            )
            .optional()?;
        match owner {
            None => {
                return Err(StoreError::NotFound {
                    what: "step",
                    id: step.get(),
                });
            }
            Some(owner) if from_db(owner)? != intent.get() => {
                return Err(Error::StepOutsideIntent { step, intent }.into());
            }
            Some(_) => {}
        }
    }
    let step_raw = step.map(|s| to_db(s.get())).transpose()?;
    conn.execute(
        "INSERT INTO run_assignments (run, intent, step) VALUES (?1, ?2, ?3)",
        params![to_db(run.get())?, to_db(intent.get())?, step_raw],
    )?;
    Ok(loaded.for_work(intent, step))
}

pub(super) fn load_run(conn: &Connection, id: RunId) -> Result<Run, StoreError> {
    let raw = to_db(id.get())?;
    let head = conn
        .query_row(
            "SELECT r.branch, r.session, a.kind, a.name
             FROM runs r JOIN actors a ON a.id = r.author WHERE r.id = ?1",
            [raw],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    actor_columns(row, 2)?,
                ))
            },
        )
        .optional()?;
    let Some((branch, session, (kind, name))) = head else {
        return Err(StoreError::NotFound {
            what: "run",
            id: id.get(),
        });
    };
    let mut run = Run::start(id, actor_from(&kind, name)?);
    if let Some(branch) = branch {
        run = run.on_branch(branch).map_err(corrupt)?;
    }
    if let Some(session) = session {
        run = run.in_session(session).map_err(corrupt)?;
    }
    let assignment = conn
        .query_row(
            "SELECT intent, step FROM run_assignments WHERE run = ?1 ORDER BY id DESC LIMIT 1",
            [raw],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()?;
    if let Some((intent, step)) = assignment {
        let step = step.map(from_db).transpose()?.map(StepId::new);
        run = run.for_work(IntentId::new(from_db(intent)?), step);
    }
    let last_event = conn
        .query_row(
            "SELECT kind, reason FROM run_events WHERE run = ?1 ORDER BY id DESC LIMIT 1",
            [raw],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?;
    match last_event {
        Some((kind, Some(reason))) if kind == "ended" => run.end(reason).map_err(corrupt),
        Some((kind, None)) if kind == "resumed" => Ok(run),
        Some((kind, _)) => Err(StoreError::Corrupt(format!(
            "unreadable run event `{kind}`"
        ))),
        None => Ok(run),
    }
}

pub(super) fn end_run(conn: &Connection, id: RunId, reason: &str) -> Result<Run, StoreError> {
    let run = load_run(conn, id)?.end(reason)?;
    conn.execute(
        "INSERT INTO run_events (run, kind, reason) VALUES (?1, 'ended', ?2)",
        params![to_db(id.get())?, run.ended()],
    )?;
    Ok(run)
}

pub(super) fn resume_run(conn: &Connection, id: RunId) -> Result<Run, StoreError> {
    let run = load_run(conn, id)?.resume()?;
    conn.execute(
        "INSERT INTO run_events (run, kind) VALUES (?1, 'resumed')",
        [to_db(id.get())?],
    )?;
    Ok(run)
}

pub(super) fn run_for_session(conn: &Connection, session: &str) -> Result<Option<Run>, StoreError> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM runs WHERE session = ?1 ORDER BY id DESC LIMIT 1",
            [session.trim()],
            |row| row.get(0),
        )
        .optional()?;
    id.map(|id| load_run(conn, RunId::new(from_db(id)?)))
        .transpose()
}

pub(super) fn runs(conn: &Connection) -> Result<Vec<Run>, StoreError> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM runs ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    ids.into_iter()
        .map(|id| load_run(conn, RunId::new(from_db(id)?)))
        .collect()
}
