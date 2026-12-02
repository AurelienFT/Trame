//! Proofs and their evidence.

use tramed_core::{
    Actor, CommitSha, CriterionId, Evidence, IntentKind, Level, Moment, Proof, ProofId,
    ProofProposal, RepoPath, StoreError, Verdict,
};

use super::intents::intent_kind_from;
use super::{Tx, actor_at, corrupt, from_db, get, to_db};

/// The kind of the intent a criterion belongs to. "Fix confirmed" evidence
/// is only allowed on a fix.
fn kind_of(tx: &mut Tx<'_>, criterion: CriterionId) -> Result<IntentKind, StoreError> {
    let project = tx.project;
    let row = tx.one(
        "SELECT i.kind FROM criteria c
         JOIN intents i ON i.project = c.project AND i.id = c.intent
         WHERE c.project = $1 AND c.id = $2",
        &[&project, &to_db(criterion.get())?],
    )?;
    match row {
        Some(row) => {
            let kind: String = get(&row, 0)?;
            intent_kind_from(&kind)
        }
        None => Err(StoreError::NotFound {
            what: "criterion",
            id: criterion.get(),
        }),
    }
}

/// An evidence as `(kind, detail, location)` columns.
fn evidence_columns(evidence: &Evidence) -> (&'static str, &str, Option<&str>) {
    match evidence {
        Evidence::Claim { note } => ("claim", note, None),
        Evidence::CodeCitation {
            location,
            explanation,
        } => ("code_citation", explanation, Some(location)),
        Evidence::Test { name } => ("test", name, None),
        Evidence::Reproduction { report } => ("reproduction", report, None),
        Evidence::FixConfirmed { failing_test } => ("fix_confirmed", failing_test, None),
    }
}

fn evidence_from(
    kind: &str,
    detail: String,
    location: Option<String>,
) -> Result<Evidence, StoreError> {
    Ok(match (kind, location) {
        ("claim", None) => Evidence::Claim { note: detail },
        ("code_citation", Some(location)) => Evidence::CodeCitation {
            location,
            explanation: detail,
        },
        ("test", None) => Evidence::Test { name: detail },
        ("reproduction", None) => Evidence::Reproduction { report: detail },
        ("fix_confirmed", None) => Evidence::FixConfirmed {
            failing_test: detail,
        },
        (other, _) => {
            return Err(StoreError::Corrupt(format!(
                "unreadable evidence `{other}`"
            )));
        }
    })
}

fn insert_evidence(
    tx: &mut Tx<'_>,
    proof: ProofId,
    evidence: &Evidence,
    added_by: &Actor,
) -> Result<(), StoreError> {
    let (kind, detail, location) = evidence_columns(evidence);
    let (project, added_by) = (tx.project, tx.actor_id(added_by)?);
    tx.run(
        "INSERT INTO proof_evidence (project, proof, kind, detail, location, added_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
        &[
            &project,
            &to_db(proof.get())?,
            &kind,
            &detail,
            &location,
            &added_by,
        ],
    )
}

pub(super) fn attach_proof(tx: &mut Tx<'_>, proposal: ProofProposal) -> Result<Proof, StoreError> {
    let kind = kind_of(tx, proposal.criterion)?;
    let id = ProofId::new(tx.next_id("proofs")?);
    // The database's clock dates the proof, to the second, so that the
    // proof returned here equals the one read back later.
    let now: i64 = match tx.one("SELECT floor(extract(epoch FROM now()))::bigint", &[])? {
        Some(row) => get(&row, 0)?,
        None => return Err(StoreError::Corrupt("the database gave no time".into())),
    };
    let proof = Proof::accept(id, proposal, kind, Moment::from_unix_seconds(from_db(now)?))?;
    let (project, raw) = (tx.project, to_db(id.get())?);
    let author = tx.actor_id(proof.author())?;
    tx.run(
        "INSERT INTO proofs
             (project, id, criterion, commit_sha, verdict, claimed_level, author, recorded_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, to_timestamp($8::bigint))",
        &[
            &project,
            &raw,
            &to_db(proof.criterion().get())?,
            &proof.commit().as_str(),
            &proof.verdict().code(),
            &proof.claimed_level().code(),
            &author,
            &now,
        ],
    )?;
    for evidence in proof.evidence() {
        insert_evidence(tx, id, evidence, proof.author())?;
    }
    for path in proof.covers() {
        tx.run(
            "INSERT INTO proof_paths (project, proof, path) VALUES ($1, $2, $3)",
            &[&project, &raw, &path.as_str()],
        )?;
    }
    Ok(proof)
}

pub(super) fn raise_proof(
    tx: &mut Tx<'_>,
    id: ProofId,
    evidence: Evidence,
    by: &Actor,
) -> Result<Proof, StoreError> {
    let mut proof = load_proof(tx, id)?;
    let kind = kind_of(tx, proof.criterion())?;
    proof.raise(evidence.clone(), by, kind)?;
    insert_evidence(tx, id, &evidence, by)?;
    Ok(proof)
}

/// Rebuilds a proof by replaying its evidence through the domain type: the
/// level is worked out again, never read from the database.
pub(super) fn load_proof(tx: &mut Tx<'_>, id: ProofId) -> Result<Proof, StoreError> {
    let (project, raw) = (tx.project, to_db(id.get())?);
    let head = tx.one(
        "SELECT p.criterion, p.commit_sha, p.verdict, p.claimed_level, a.kind, a.name,
                floor(extract(epoch FROM p.recorded_at))::bigint
         FROM proofs p JOIN actors a ON a.id = p.author
         WHERE p.project = $1 AND p.id = $2",
        &[&project, &raw],
    )?;
    let Some(head) = head else {
        return Err(StoreError::NotFound {
            what: "proof",
            id: id.get(),
        });
    };
    let criterion = CriterionId::new(from_db(get(&head, 0)?)?);
    let (commit, verdict, claimed): (String, String, String) =
        (get(&head, 1)?, get(&head, 2)?, get(&head, 3)?);
    let author = actor_at(&head, 4)?;
    let recorded: i64 = get(&head, 6)?;
    let recorded_at = Moment::from_unix_seconds(from_db(recorded)?);
    let intent_kind = kind_of(tx, criterion)?;
    let verdict = Verdict::ALL
        .into_iter()
        .find(|v| v.code() == verdict)
        .ok_or_else(|| StoreError::Corrupt(format!("unknown verdict `{verdict}`")))?;
    let claimed_level = Level::ALL
        .into_iter()
        .find(|l| l.code() == claimed)
        .ok_or_else(|| StoreError::Corrupt(format!("unknown level `{claimed}`")))?;
    let commit = CommitSha::parse(&commit).map_err(corrupt)?;

    let stored = tx.all(
        "SELECT path FROM proof_paths WHERE project = $1 AND proof = $2 ORDER BY path",
        &[&project, &raw],
    )?;
    let mut covers = Vec::with_capacity(stored.len());
    for row in &stored {
        let path: String = get(row, 0)?;
        covers.push(RepoPath::parse(&path).map_err(corrupt)?);
    }

    let rows = tx.all(
        "SELECT e.kind, e.detail, e.location, a.kind, a.name
         FROM proof_evidence e JOIN actors a ON a.id = e.added_by
         WHERE e.project = $1 AND e.proof = $2 ORDER BY e.seq",
        &[&project, &raw],
    )?;
    let mut rows = rows.iter();
    let Some(first) = rows.next() else {
        return Err(StoreError::Corrupt(format!(
            "proof {} has no evidence",
            id.get()
        )));
    };
    let evidence_at = |row: &postgres::Row| -> Result<Evidence, StoreError> {
        let kind: String = get(row, 0)?;
        evidence_from(&kind, get(row, 1)?, get(row, 2)?)
    };
    let proposal = ProofProposal {
        criterion,
        commit,
        verdict,
        claimed_level,
        evidence: evidence_at(first)?,
        covers,
        author,
    };
    let mut proof = Proof::accept(id, proposal, intent_kind, recorded_at).map_err(corrupt)?;
    for row in rows {
        proof
            .raise(evidence_at(row)?, &actor_at(row, 3)?, intent_kind)
            .map_err(corrupt)?;
    }
    Ok(proof)
}

pub(super) fn proofs_for(
    tx: &mut Tx<'_>,
    criterion: CriterionId,
) -> Result<Vec<Proof>, StoreError> {
    tx.must_exist("criteria", "criterion", criterion.get())?;
    let project = tx.project;
    let rows = tx.all(
        "SELECT id FROM proofs WHERE project = $1 AND criterion = $2 ORDER BY id",
        &[&project, &to_db(criterion.get())?],
    )?;
    let mut proofs = Vec::with_capacity(rows.len());
    for row in &rows {
        proofs.push(load_proof(tx, ProofId::new(from_db(get(row, 0)?)?))?);
    }
    Ok(proofs)
}
