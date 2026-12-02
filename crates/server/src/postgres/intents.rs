//! Intents, their criteria and their approvals.

use tramed_core::{Actor, CriterionId, Intent, IntentId, IntentKind, StoreError};

use super::{Tx, actor_at, corrupt, from_db, get, to_db};

pub(super) fn intent_kind_code(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::Feature => "feature",
        IntentKind::Fix => "fix",
        IntentKind::Chore => "chore",
    }
}

pub(super) fn intent_kind_from(kind: &str) -> Result<IntentKind, StoreError> {
    match kind {
        "feature" => Ok(IntentKind::Feature),
        "fix" => Ok(IntentKind::Fix),
        "chore" => Ok(IntentKind::Chore),
        other => Err(StoreError::Corrupt(format!(
            "unknown intent kind `{other}`"
        ))),
    }
}

pub(super) fn propose_intent(
    tx: &mut Tx<'_>,
    kind: IntentKind,
    title: &str,
    reason: &str,
    by: &Actor,
) -> Result<Intent, StoreError> {
    let id = tx.next_id("intents")?;
    let intent = Intent::propose(IntentId::new(id), kind, title, reason, by.clone())?;
    let (project, proposed_by) = (tx.project, tx.actor_id(by)?);
    tx.run(
        "INSERT INTO intents (project, id, kind, title, reason, proposed_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
        &[
            &project,
            &to_db(id)?,
            &intent_kind_code(kind),
            &intent.title(),
            &intent.reason(),
            &proposed_by,
        ],
    )?;
    Ok(intent)
}

pub(super) fn propose_criterion(
    tx: &mut Tx<'_>,
    intent: IntentId,
    statement: &str,
    by: &Actor,
) -> Result<Intent, StoreError> {
    let mut loaded = load_intent(tx, intent)?;
    let id = tx.next_id("criteria")?;
    loaded.propose_criterion(CriterionId::new(id), statement, by.clone())?;
    let stored = loaded
        .criteria()
        .last()
        .map_or(statement, |criterion| criterion.statement())
        .to_owned();
    let (project, proposed_by) = (tx.project, tx.actor_id(by)?);
    tx.run(
        "INSERT INTO criteria (project, id, intent, statement, proposed_by)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &project,
            &to_db(id)?,
            &to_db(intent.get())?,
            &stored,
            &proposed_by,
        ],
    )?;
    Ok(loaded)
}

pub(super) fn approve_intent(
    tx: &mut Tx<'_>,
    intent: IntentId,
    by: &Actor,
) -> Result<Intent, StoreError> {
    let mut loaded = load_intent(tx, intent)?;
    loaded.approve(by)?;
    // `approve` refuses an intent without criteria, so there is a last one.
    let Some(last) = loaded.criteria().last() else {
        return Err(StoreError::Corrupt(
            "approved intent has no criteria".into(),
        ));
    };
    let last = to_db(last.id().get())?;
    let (project, approved_by) = (tx.project, tx.actor_id(by)?);
    tx.run(
        "INSERT INTO intent_approvals (project, intent, last_criterion, approved_by)
         VALUES ($1, $2, $3, $4)",
        &[&project, &to_db(intent.get())?, &last, &approved_by],
    )?;
    Ok(loaded)
}

/// Rebuilds an intent by replaying its facts through the domain type, so a
/// loaded intent has passed the same rules as a new one.
pub(super) fn load_intent(tx: &mut Tx<'_>, id: IntentId) -> Result<Intent, StoreError> {
    let (project, raw) = (tx.project, to_db(id.get())?);
    let head = tx.one(
        "SELECT i.kind, i.title, i.reason, a.kind, a.name
         FROM intents i JOIN actors a ON a.id = i.proposed_by
         WHERE i.project = $1 AND i.id = $2",
        &[&project, &raw],
    )?;
    let Some(head) = head else {
        return Err(StoreError::NotFound {
            what: "intent",
            id: id.get(),
        });
    };
    let kind: String = get(&head, 0)?;
    let (title, reason): (String, String) = (get(&head, 1)?, get(&head, 2)?);
    let mut intent = Intent::propose(
        id,
        intent_kind_from(&kind)?,
        title,
        reason,
        actor_at(&head, 3)?,
    )
    .map_err(corrupt)?;

    let approval = tx.one(
        "SELECT p.last_criterion, a.kind, a.name
         FROM intent_approvals p JOIN actors a ON a.id = p.approved_by
         WHERE p.project = $1 AND p.intent = $2 ORDER BY p.seq DESC LIMIT 1",
        &[&project, &raw],
    )?;
    let mut approval = match approval {
        Some(row) => Some((from_db(get(&row, 0)?)?, actor_at(&row, 1)?)),
        None => None,
    };

    let criteria = tx.all(
        "SELECT c.id, c.statement, a.kind, a.name
         FROM criteria c JOIN actors a ON a.id = c.proposed_by
         WHERE c.project = $1 AND c.intent = $2 ORDER BY c.id",
        &[&project, &raw],
    )?;
    for row in &criteria {
        let criterion = from_db(get(row, 0)?)?;
        let statement: String = get(row, 1)?;
        // The latest approval was given once this criterion existed.
        if let Some((_, by)) = approval.take_if(|(last, _)| *last < criterion) {
            intent.approve(&by).map_err(corrupt)?;
        }
        intent
            .propose_criterion(CriterionId::new(criterion), statement, actor_at(row, 2)?)
            .map_err(corrupt)?;
    }
    if let Some((_, by)) = approval {
        intent.approve(&by).map_err(corrupt)?;
    }
    Ok(intent)
}

pub(super) fn intents(tx: &mut Tx<'_>) -> Result<Vec<Intent>, StoreError> {
    let project = tx.project;
    let rows = tx.all(
        "SELECT id FROM intents WHERE project = $1 ORDER BY id",
        &[&project],
    )?;
    let mut intents = Vec::with_capacity(rows.len());
    for row in &rows {
        intents.push(load_intent(tx, IntentId::new(from_db(get(row, 0)?)?))?);
    }
    Ok(intents)
}
