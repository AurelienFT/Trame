//! Making a project from an archive of a local database.

use tramed_core::archive::{Archive, Who};
use tramed_core::{IntentId, Moment, PlanId, ProofId, RunId, StoreError};

use super::intents::load_intent;
use super::organisations::{PROJECT_COLUMNS, address_taken};
use super::proofs::load_proof;
use super::work::{load_plan, load_run};
use super::{Database, Tx, backend, get, to_db};
use crate::organisations::ProjectInfo;

/// Seconds since 1970 as a stored date.
fn at(moment: Moment) -> Result<i64, StoreError> {
    to_db(moment.unix_seconds())
}

impl Database {
    /// Adds a project to an organisation, holding what `archive` holds:
    /// each fact with its number, its author and its date. `by` is who
    /// moves it here, kept with the project.
    ///
    /// All or nothing. Every object is read back through the domain types
    /// before the project is kept, so an archive that breaks a rule leaves
    /// no project behind and is refused as [`StoreError::Corrupt`].
    pub fn import_project(
        &self,
        organisation: u64,
        (name, address): (&str, &str),
        archive: &Archive,
        by: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        let organisation_raw = to_db(organisation)?;
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        let known = tx
            .query_opt(
                "SELECT 1 FROM organisations WHERE id = $1",
                &[&organisation_raw],
            )
            .map_err(backend)?;
        if known.is_none() {
            return Err(StoreError::NotFound {
                what: "organisation",
                id: organisation,
            });
        }
        let row = tx
            .query_one(
                "INSERT INTO projects (organisation, name) VALUES ($1, $2) RETURNING id",
                &[&organisation_raw, &name],
            )
            .map_err(backend)?;
        let project: i64 = get(&row, 0)?;
        match tx.execute(
            "INSERT INTO project_names (project, organisation, name, address)
             VALUES ($1, $2, $3, $4)",
            &[&project, &organisation_raw, &name, &address],
        ) {
            Ok(_) => {}
            Err(e) if address_taken(&e) => return Ok(None),
            Err(e) => return Err(backend(e)),
        }
        let mut tx = Tx { tx, project };

        insert(&mut tx, archive).map_err(refused)?;
        for intent in &archive.intents {
            load_intent(&mut tx, IntentId::new(intent.id))?;
        }
        for plan in &archive.plans {
            load_plan(&mut tx, PlanId::new(plan.id))?;
        }
        for run in &archive.runs {
            load_run(&mut tx, RunId::new(run.id))?;
        }
        for proof in &archive.proofs {
            load_proof(&mut tx, ProofId::new(proof.id))?;
        }

        tx.run(
            "INSERT INTO project_imports (project, imported_by) VALUES ($1, $2)",
            &[&project, &by],
        )?;
        let sql = format!("SELECT {PROJECT_COLUMNS} WHERE p.id = $1");
        let row = tx.tx.query_one(&sql, &[&project]).map_err(backend)?;
        let info = super::organisations::project_at(&row)?;
        tx.tx.commit().map_err(backend)?;
        Ok(Some(info))
    }
}

/// What the schema refuses is the archive's fault, not the database's: a
/// broken constraint, a value that does not fit its column, or one of the
/// schema's own rules.
fn refused(error: StoreError) -> StoreError {
    let StoreError::Backend(e) = error else {
        return error;
    };
    let code = e
        .downcast_ref::<postgres::Error>()
        .and_then(postgres::Error::code)
        .map(postgres::error::SqlState::code);
    match code {
        Some(code) if code.starts_with("23") || code.starts_with("22") || code == "P0001" => {
            StoreError::Corrupt(format!("the archive breaks a rule: {e}"))
        }
        _ => StoreError::Backend(e),
    }
}

/// The row of `who`, added on first sight. The schema refuses a kind it
/// does not know and an empty name.
fn actor(tx: &mut Tx<'_>, who: &Who) -> Result<i64, StoreError> {
    tx.run(
        "INSERT INTO actors (kind, name) VALUES ($1, $2) ON CONFLICT (kind, name) DO NOTHING",
        &[&who.kind, &who.name],
    )?;
    let row = tx
        .tx
        .query_one(
            "SELECT id FROM actors WHERE kind = $1 AND name = $2",
            &[&who.kind, &who.name],
        )
        .map_err(backend)?;
    get(&row, 0)
}

fn insert(tx: &mut Tx<'_>, archive: &Archive) -> Result<(), StoreError> {
    let project = tx.project;
    for signal in &archive.signals {
        let source = actor(tx, &signal.source)?;
        tx.run(
            "INSERT INTO signals (project, id, summary, source, recorded_at)
             VALUES ($1, $2, $3, $4, to_timestamp($5::bigint))",
            &[
                &project,
                &to_db(signal.id)?,
                &signal.summary,
                &source,
                &at(signal.recorded_at)?,
            ],
        )?;
    }
    for intent in &archive.intents {
        let proposed_by = actor(tx, &intent.proposed_by)?;
        tx.run(
            "INSERT INTO intents (project, id, kind, title, reason, proposed_by, recorded_at)
             VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint))",
            &[
                &project,
                &to_db(intent.id)?,
                &intent.kind,
                &intent.title,
                &intent.reason,
                &proposed_by,
                &at(intent.recorded_at)?,
            ],
        )?;
        for criterion in &intent.criteria {
            let proposed_by = actor(tx, &criterion.proposed_by)?;
            tx.run(
                "INSERT INTO criteria (project, id, intent, statement, proposed_by, recorded_at)
                 VALUES ($1, $2, $3, $4, $5, to_timestamp($6::bigint))",
                &[
                    &project,
                    &to_db(criterion.id)?,
                    &to_db(intent.id)?,
                    &criterion.statement,
                    &proposed_by,
                    &at(criterion.recorded_at)?,
                ],
            )?;
        }
    }
    for decision in &archive.decisions {
        let author = actor(tx, &decision.author)?;
        tx.run(
            "INSERT INTO decisions (project, id, title, choice, reason, author, recorded_at)
             VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint))",
            &[
                &project,
                &to_db(decision.id)?,
                &decision.title,
                &decision.choice,
                &decision.reason,
                &author,
                &at(decision.recorded_at)?,
            ],
        )?;
    }
    for plan in &archive.plans {
        let author = actor(tx, &plan.author)?;
        let plan_id = to_db(plan.id)?;
        tx.run(
            "INSERT INTO plans (project, id, intent, author, recorded_at)
             VALUES ($1, $2, $3, $4, to_timestamp($5::bigint))",
            &[
                &project,
                &plan_id,
                &to_db(plan.intent)?,
                &author,
                &at(plan.recorded_at)?,
            ],
        )?;
        for step in &plan.steps {
            let position = i32::try_from(step.position)
                .map_err(|_| StoreError::Corrupt("a step's position is too large".into()))?;
            tx.run(
                "INSERT INTO steps (project, id, plan, position, title)
                 VALUES ($1, $2, $3, $4, $5)",
                &[&project, &to_db(step.id)?, &plan_id, &position, &step.title],
            )?;
        }
        for step in &plan.steps {
            for dependency in &step.depends_on {
                tx.run(
                    "INSERT INTO step_dependencies (project, plan, step, depends_on)
                     VALUES ($1, $2, $3, $4)",
                    &[&project, &plan_id, &to_db(step.id)?, &to_db(*dependency)?],
                )?;
            }
        }
    }
    for run in &archive.runs {
        let author = actor(tx, &run.author)?;
        let run_id = to_db(run.id)?;
        tx.run(
            "INSERT INTO runs (project, id, author, branch, session, recorded_at)
             VALUES ($1, $2, $3, $4, $5, to_timestamp($6::bigint))",
            &[
                &project,
                &run_id,
                &author,
                &run.branch,
                &run.session,
                &at(run.recorded_at)?,
            ],
        )?;
        for assignment in &run.assignments {
            tx.run(
                "INSERT INTO run_assignments (project, run, intent, step, recorded_at)
                 VALUES ($1, $2, $3, $4, to_timestamp($5::bigint))",
                &[
                    &project,
                    &run_id,
                    &to_db(assignment.intent)?,
                    &assignment.step.map(to_db).transpose()?,
                    &at(assignment.recorded_at)?,
                ],
            )?;
        }
        for event in &run.events {
            tx.run(
                "INSERT INTO run_events (project, run, kind, reason, recorded_at)
                 VALUES ($1, $2, $3, $4, to_timestamp($5::bigint))",
                &[
                    &project,
                    &run_id,
                    &event.kind,
                    &event.reason,
                    &at(event.recorded_at)?,
                ],
            )?;
        }
    }
    for proof in &archive.proofs {
        let author = actor(tx, &proof.author)?;
        let proof_id = to_db(proof.id)?;
        tx.run(
            "INSERT INTO proofs
                 (project, id, criterion, commit_sha, verdict, claimed_level, author, recorded_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, to_timestamp($8::bigint))",
            &[
                &project,
                &proof_id,
                &to_db(proof.criterion)?,
                &proof.commit,
                &proof.verdict,
                &proof.claimed_level,
                &author,
                &at(proof.recorded_at)?,
            ],
        )?;
        for evidence in &proof.evidence {
            let added_by = actor(tx, &evidence.added_by)?;
            tx.run(
                "INSERT INTO proof_evidence
                     (project, proof, kind, detail, location, added_by, recorded_at)
                 VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint))",
                &[
                    &project,
                    &proof_id,
                    &evidence.kind,
                    &evidence.detail,
                    &evidence.location,
                    &added_by,
                    &at(evidence.recorded_at)?,
                ],
            )?;
        }
        for path in &proof.paths {
            tx.run(
                "INSERT INTO proof_paths (project, proof, path) VALUES ($1, $2, $3)",
                &[&project, &proof_id, path],
            )?;
        }
    }
    Ok(())
}
