//! Proofs and their evidence.

use rusqlite::{Connection, OptionalExtension, params};

use super::work::must_exist;
use super::{
    actor_columns, actor_from, actor_id, corrupt, from_db, intent_kind_from, next_id, to_db,
};
use crate::store::StoreError;
use crate::{
    Actor, CommitSha, CriterionId, Evidence, IntentKind, Level, Moment, Proof, ProofId,
    ProofProposal, RepoPath, Verdict,
};

/// The kind of the intent a criterion belongs to.
fn kind_of(conn: &Connection, criterion: CriterionId) -> Result<IntentKind, StoreError> {
    let kind: Option<String> = conn
        .query_row(
            "SELECT i.kind FROM criteria c JOIN intents i ON i.id = c.intent WHERE c.id = ?1",
            [to_db(criterion.get())?],
            |row| row.get(0),
        )
        .optional()?;
    match kind {
        Some(kind) => intent_kind_from(&kind),
        None => Err(StoreError::NotFound {
            what: "criterion",
            id: criterion.get(),
        }),
    }
}

/// `(kind, detail, location)` as stored.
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
    conn: &Connection,
    proof: ProofId,
    evidence: &Evidence,
    added_by: &Actor,
) -> Result<(), StoreError> {
    let (kind, detail, location) = evidence_columns(evidence);
    conn.execute(
        "INSERT INTO proof_evidence (proof, kind, detail, location, added_by)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            to_db(proof.get())?,
            kind,
            detail,
            location,
            actor_id(conn, added_by)?
        ],
    )?;
    Ok(())
}

pub(super) fn attach_proof(
    conn: &Connection,
    proposal: ProofProposal,
) -> Result<Proof, StoreError> {
    let kind = kind_of(conn, proposal.criterion)?;
    let id = ProofId::new(next_id(conn, "proofs")?);
    // The store's clock dates the proof, to the second, so that the proof
    // returned here equals the one read back later.
    let now: i64 = conn.query_row("SELECT CAST(strftime('%s', 'now') AS INTEGER)", [], |row| {
        row.get(0)
    })?;
    let proof = Proof::accept(id, proposal, kind, Moment::from_unix_seconds(from_db(now)?))?;
    conn.execute(
        "INSERT INTO proofs (id, criterion, commit_sha, verdict, claimed_level, author, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%Y-%m-%dT%H:%M:%fZ', ?7, 'unixepoch'))",
        params![
            to_db(id.get())?,
            to_db(proof.criterion().get())?,
            proof.commit().as_str(),
            proof.verdict().code(),
            proof.claimed_level().code(),
            actor_id(conn, proof.author())?,
            now
        ],
    )?;
    for evidence in proof.evidence() {
        insert_evidence(conn, id, evidence, proof.author())?;
    }
    for path in proof.covers() {
        conn.execute(
            "INSERT INTO proof_paths (proof, path) VALUES (?1, ?2)",
            params![to_db(id.get())?, path.as_str()],
        )?;
    }
    Ok(proof)
}

pub(super) fn raise_proof(
    conn: &Connection,
    id: ProofId,
    evidence: Evidence,
    by: &Actor,
) -> Result<Proof, StoreError> {
    let mut proof = load_proof(conn, id)?;
    let kind = kind_of(conn, proof.criterion())?;
    proof.raise(evidence.clone(), by, kind)?;
    insert_evidence(conn, id, &evidence, by)?;
    Ok(proof)
}

/// Rebuilds a proof by replaying its evidence: the author's first, then each
/// raise. The level is recomputed, never read.
pub(super) fn load_proof(conn: &Connection, id: ProofId) -> Result<Proof, StoreError> {
    let raw = to_db(id.get())?;
    let head = conn
        .query_row(
            "SELECT p.criterion, p.commit_sha, p.verdict, p.claimed_level, a.kind, a.name,
                    CAST(strftime('%s', p.recorded_at) AS INTEGER)
             FROM proofs p JOIN actors a ON a.id = p.author WHERE p.id = ?1",
            [raw],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    actor_columns(row, 4)?,
                    row.get::<_, i64>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((criterion, commit, verdict, claimed, (kind, name), recorded_at)) = head else {
        return Err(StoreError::NotFound {
            what: "proof",
            id: id.get(),
        });
    };
    let criterion = CriterionId::new(from_db(criterion)?);
    let recorded_at = Moment::from_unix_seconds(from_db(recorded_at)?);
    let intent_kind = kind_of(conn, criterion)?;
    let verdict = Verdict::ALL
        .into_iter()
        .find(|v| v.code() == verdict)
        .ok_or_else(|| StoreError::Corrupt(format!("unknown verdict `{verdict}`")))?;
    let claimed_level = Level::ALL
        .into_iter()
        .find(|l| l.code() == claimed)
        .ok_or_else(|| StoreError::Corrupt(format!("unknown level `{claimed}`")))?;
    let author = actor_from(&kind, name)?;
    let commit = CommitSha::parse(&commit).map_err(corrupt)?;

    let stored: Vec<String> = conn
        .prepare("SELECT path FROM proof_paths WHERE proof = ?1 ORDER BY path")?
        .query_map([raw], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut covers = Vec::with_capacity(stored.len());
    for path in &stored {
        covers.push(RepoPath::parse(path).map_err(corrupt)?);
    }

    let mut stmt = conn.prepare(
        "SELECT e.kind, e.detail, e.location, a.kind, a.name
         FROM proof_evidence e JOIN actors a ON a.id = e.added_by
         WHERE e.proof = ?1 ORDER BY e.id",
    )?;
    let rows = stmt.query_map([raw], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            actor_columns(row, 3)?,
        ))
    })?;
    let mut proof: Option<Proof> = None;
    let mut first = Some((commit, author, covers));
    for row in rows {
        let (kind, detail, location, (actor_kind, actor_name)) = row?;
        let evidence = evidence_from(&kind, detail, location)?;
        match (&mut proof, first.take()) {
            (None, Some((commit, author, covers))) => {
                let proposal = ProofProposal {
                    criterion,
                    commit,
                    verdict,
                    claimed_level,
                    evidence,
                    covers,
                    author,
                };
                proof =
                    Some(Proof::accept(id, proposal, intent_kind, recorded_at).map_err(corrupt)?);
            }
            (Some(proof), _) => {
                let by = actor_from(&actor_kind, actor_name)?;
                proof.raise(evidence, &by, intent_kind).map_err(corrupt)?;
            }
            (None, None) => unreachable_state()?,
        }
    }
    proof.ok_or_else(|| StoreError::Corrupt(format!("proof {} has no evidence", id.get())))
}

/// `first` is only taken when the proof is built, so both cannot be empty.
fn unreachable_state() -> Result<(), StoreError> {
    Err(StoreError::Corrupt("proof replay lost its author".into()))
}

pub(super) fn proofs_for(
    conn: &Connection,
    criterion: CriterionId,
) -> Result<Vec<Proof>, StoreError> {
    must_exist(conn, "criteria", "criterion", criterion.get())?;
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM proofs WHERE criterion = ?1 ORDER BY id")?
        .query_map([to_db(criterion.get())?], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    ids.into_iter()
        .map(|id| load_proof(conn, ProofId::new(from_db(id)?)))
        .collect()
}
