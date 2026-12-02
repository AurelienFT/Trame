//! Plans and runs.

use tramed_core::{
    Actor, Error, IntentId, Plan, PlanId, Run, RunId, Step, StepDraft, StepId, StoreError,
};

use super::{Tx, actor_at, corrupt, from_db, get, to_db};

pub(super) fn write_plan(
    tx: &mut Tx<'_>,
    intent: IntentId,
    author: &Actor,
    drafts: &[StepDraft],
) -> Result<Plan, StoreError> {
    tx.must_exist("intents", "intent", intent.get())?;
    let plan_id = tx.next_id("plans")?;
    let first_step = tx.next_id("steps")?;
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

    let (project, plan_raw) = (tx.project, to_db(plan_id)?);
    let author = tx.actor_id(author)?;
    tx.run(
        "INSERT INTO plans (project, id, intent, author) VALUES ($1, $2, $3, $4)",
        &[&project, &plan_raw, &to_db(intent.get())?, &author],
    )?;
    for (position, step) in plan.steps().iter().enumerate() {
        let position = i32::try_from(position)
            .map_err(|_| StoreError::Corrupt("the plan has too many steps".into()))?;
        tx.run(
            "INSERT INTO steps (project, id, plan, position, title) VALUES ($1, $2, $3, $4, $5)",
            &[
                &project,
                &to_db(step.id().get())?,
                &plan_raw,
                &position,
                &step.title(),
            ],
        )?;
    }
    for step in plan.steps() {
        for dependency in step.depends_on() {
            tx.run(
                "INSERT INTO step_dependencies (project, plan, step, depends_on)
                 VALUES ($1, $2, $3, $4)",
                &[
                    &project,
                    &plan_raw,
                    &to_db(step.id().get())?,
                    &to_db(dependency.get())?,
                ],
            )?;
        }
    }
    Ok(plan)
}

pub(super) fn load_plan(tx: &mut Tx<'_>, id: PlanId) -> Result<Plan, StoreError> {
    let (project, raw) = (tx.project, to_db(id.get())?);
    let head = tx.one(
        "SELECT p.intent, a.kind, a.name
         FROM plans p JOIN actors a ON a.id = p.author
         WHERE p.project = $1 AND p.id = $2",
        &[&project, &raw],
    )?;
    let Some(head) = head else {
        return Err(StoreError::NotFound {
            what: "plan",
            id: id.get(),
        });
    };
    let intent = IntentId::new(from_db(get(&head, 0)?)?);
    let author = actor_at(&head, 1)?;

    let rows = tx.all(
        "SELECT id, title FROM steps WHERE project = $1 AND plan = $2 ORDER BY position",
        &[&project, &raw],
    )?;
    let mut steps = Vec::with_capacity(rows.len());
    for row in &rows {
        let step: i64 = get(row, 0)?;
        let title: String = get(row, 1)?;
        let dependencies = tx.all(
            "SELECT depends_on FROM step_dependencies
             WHERE project = $1 AND step = $2 ORDER BY depends_on",
            &[&project, &step],
        )?;
        let mut depends_on = Vec::with_capacity(dependencies.len());
        for dependency in &dependencies {
            depends_on.push(StepId::new(from_db(get(dependency, 0)?)?));
        }
        steps.push(Step::new(StepId::new(from_db(step)?), title, depends_on).map_err(corrupt)?);
    }
    Plan::new(id, intent, author, steps).map_err(corrupt)
}

pub(super) fn plans_for(tx: &mut Tx<'_>, intent: IntentId) -> Result<Vec<Plan>, StoreError> {
    tx.must_exist("intents", "intent", intent.get())?;
    let project = tx.project;
    let rows = tx.all(
        "SELECT id FROM plans WHERE project = $1 AND intent = $2 ORDER BY id",
        &[&project, &to_db(intent.get())?],
    )?;
    let mut plans = Vec::with_capacity(rows.len());
    for row in &rows {
        plans.push(load_plan(tx, PlanId::new(from_db(get(row, 0)?)?))?);
    }
    Ok(plans)
}

pub(super) fn start_run(
    tx: &mut Tx<'_>,
    author: &Actor,
    branch: Option<&str>,
    session: Option<&str>,
) -> Result<Run, StoreError> {
    let id = tx.next_id("runs")?;
    let mut run = Run::start(RunId::new(id), author.clone());
    if let Some(branch) = branch {
        run = run.on_branch(branch)?;
    }
    if let Some(session) = session {
        run = run.in_session(session)?;
    }
    let (project, author) = (tx.project, tx.actor_id(author)?);
    tx.run(
        "INSERT INTO runs (project, id, author, branch, session) VALUES ($1, $2, $3, $4, $5)",
        &[
            &project,
            &to_db(id)?,
            &author,
            &run.branch(),
            &run.session(),
        ],
    )?;
    Ok(run)
}

pub(super) fn assign_run(
    tx: &mut Tx<'_>,
    run: RunId,
    intent: IntentId,
    step: Option<StepId>,
) -> Result<Run, StoreError> {
    let loaded = load_run(tx, run)?;
    tx.must_exist("intents", "intent", intent.get())?;
    let project = tx.project;
    if let Some(step) = step {
        let owner = tx.one(
            "SELECT p.intent FROM steps s
             JOIN plans p ON p.project = s.project AND p.id = s.plan
             WHERE s.project = $1 AND s.id = $2",
            &[&project, &to_db(step.get())?],
        )?;
        match owner {
            None => {
                return Err(StoreError::NotFound {
                    what: "step",
                    id: step.get(),
                });
            }
            Some(owner) if from_db(get(&owner, 0)?)? != intent.get() => {
                return Err(Error::StepOutsideIntent { step, intent }.into());
            }
            Some(_) => {}
        }
    }
    let step_raw = step.map(|step| to_db(step.get())).transpose()?;
    tx.run(
        "INSERT INTO run_assignments (project, run, intent, step) VALUES ($1, $2, $3, $4)",
        &[
            &project,
            &to_db(run.get())?,
            &to_db(intent.get())?,
            &step_raw,
        ],
    )?;
    Ok(loaded.for_work(intent, step))
}

pub(super) fn load_run(tx: &mut Tx<'_>, id: RunId) -> Result<Run, StoreError> {
    let (project, raw) = (tx.project, to_db(id.get())?);
    let head = tx.one(
        "SELECT r.branch, r.session, a.kind, a.name
         FROM runs r JOIN actors a ON a.id = r.author
         WHERE r.project = $1 AND r.id = $2",
        &[&project, &raw],
    )?;
    let Some(head) = head else {
        return Err(StoreError::NotFound {
            what: "run",
            id: id.get(),
        });
    };
    let (branch, session): (Option<String>, Option<String>) = (get(&head, 0)?, get(&head, 1)?);
    let mut run = Run::start(id, actor_at(&head, 2)?);
    if let Some(branch) = branch {
        run = run.on_branch(branch).map_err(corrupt)?;
    }
    if let Some(session) = session {
        run = run.in_session(session).map_err(corrupt)?;
    }

    let assignment = tx.one(
        "SELECT intent, step FROM run_assignments
         WHERE project = $1 AND run = $2 ORDER BY seq DESC LIMIT 1",
        &[&project, &raw],
    )?;
    if let Some(row) = assignment {
        let intent = IntentId::new(from_db(get(&row, 0)?)?);
        let step: Option<i64> = get(&row, 1)?;
        let step = step.map(from_db).transpose()?.map(StepId::new);
        run = run.for_work(intent, step);
    }

    let last_event = tx.one(
        "SELECT kind, reason FROM run_events
         WHERE project = $1 AND run = $2 ORDER BY seq DESC LIMIT 1",
        &[&project, &raw],
    )?;
    let Some(event) = last_event else {
        return Ok(run);
    };
    let (kind, reason): (String, Option<String>) = (get(&event, 0)?, get(&event, 1)?);
    match (kind.as_str(), reason) {
        ("ended", Some(reason)) => run.end(reason).map_err(corrupt),
        ("resumed", None) => Ok(run),
        (other, _) => Err(StoreError::Corrupt(format!(
            "unreadable run event `{other}`"
        ))),
    }
}

pub(super) fn end_run(tx: &mut Tx<'_>, id: RunId, reason: &str) -> Result<Run, StoreError> {
    let run = load_run(tx, id)?.end(reason)?;
    let project = tx.project;
    tx.run(
        "INSERT INTO run_events (project, run, kind, reason) VALUES ($1, $2, 'ended', $3)",
        &[&project, &to_db(id.get())?, &run.ended()],
    )?;
    Ok(run)
}

pub(super) fn resume_run(tx: &mut Tx<'_>, id: RunId) -> Result<Run, StoreError> {
    let run = load_run(tx, id)?.resume()?;
    let project = tx.project;
    tx.run(
        "INSERT INTO run_events (project, run, kind) VALUES ($1, $2, 'resumed')",
        &[&project, &to_db(id.get())?],
    )?;
    Ok(run)
}

pub(super) fn run_for_session(tx: &mut Tx<'_>, session: &str) -> Result<Option<Run>, StoreError> {
    let project = tx.project;
    let row = tx.one(
        "SELECT id FROM runs WHERE project = $1 AND session = $2 ORDER BY id DESC LIMIT 1",
        &[&project, &session.trim()],
    )?;
    match row {
        Some(row) => Ok(Some(load_run(tx, RunId::new(from_db(get(&row, 0)?)?))?)),
        None => Ok(None),
    }
}

pub(super) fn runs(tx: &mut Tx<'_>) -> Result<Vec<Run>, StoreError> {
    let project = tx.project;
    let rows = tx.all(
        "SELECT id FROM runs WHERE project = $1 ORDER BY id",
        &[&project],
    )?;
    let mut runs = Vec::with_capacity(rows.len());
    for row in &rows {
        runs.push(load_run(tx, RunId::new(from_db(get(row, 0)?)?))?);
    }
    Ok(runs)
}
