//! Plans, runs and proofs through the SQLite store.

use super::*;
use crate::{
    CommitSha, Evidence, Level, PlanId, ProofId, ProofProposal, RepoPath, RunId, StepDraft, StepId,
    Verdict,
};

fn draft(title: &str, depends_on: &[usize]) -> StepDraft {
    StepDraft {
        title: title.into(),
        depends_on: depends_on.to_vec(),
    }
}

fn step_ids(plan: &Plan) -> Vec<u64> {
    plan.steps().iter().map(|s| s.id().get()).collect()
}

fn sha() -> Result<CommitSha, Error> {
    CommitSha::parse(&"ab".repeat(20))
}

fn test_evidence() -> Evidence {
    Evidence::Test {
        name: "store::tests::round_trip".into(),
    }
}

fn reproduction() -> Evidence {
    Evidence::Reproduction {
        report: "ran the suite on a clean clone".into(),
    }
}

fn proposal(
    intent: &Intent,
    claimed: Level,
    evidence: Evidence,
) -> Result<ProofProposal, Box<dyn std::error::Error>> {
    Ok(ProofProposal {
        criterion: intent.criteria()[0].id(),
        commit: sha()?,
        verdict: Verdict::Established,
        claimed_level: claimed,
        evidence,
        covers: Vec::new(),
        author: claude()?,
    })
}

// --- Plans --------------------------------------------------------------------

#[test]
fn a_plan_round_trips_with_steps_after_their_dependencies() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[
            draft("ship", &[1, 2]),
            draft("model", &[]),
            draft("store", &[1]),
        ],
    )?;
    let titles: Vec<_> = plan.steps().iter().map(|s| s.title()).collect();
    assert_eq!(titles, ["model", "store", "ship"]);
    assert_eq!(plan.intent(), intent.id());
    assert_eq!(plan.steps()[2].depends_on().len(), 2);
    drop(store);

    let store = reopen(&db.path())?;
    assert_eq!(store.plan(plan.id())?, plan);
    assert_eq!(store.plans_for(intent.id())?, [plan]);
    Ok(())
}

#[test]
fn an_intent_can_get_several_plans_oldest_first() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let first = store.write_plan(intent.id(), &claude()?, &[draft("a", &[])])?;
    let second = store.write_plan(intent.id(), &ada()?, &[draft("b", &[]), draft("c", &[0])])?;
    assert_ne!(step_ids(&first), step_ids(&second));
    assert_eq!(store.plans_for(intent.id())?, [first, second]);
    Ok(())
}

#[test]
fn a_dependency_listed_twice_is_stored_once() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[draft("a", &[]), draft("b", &[0, 0])],
    )?;
    assert_eq!(plan.steps()[1].depends_on().len(), 1);
    assert_eq!(store.plan(plan.id())?, plan);
    Ok(())
}

#[test]
fn a_refused_plan_stores_nothing() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let who = claude()?;

    let cycle = store.write_plan(intent.id(), &who, &[draft("a", &[1]), draft("b", &[0])]);
    assert!(matches!(
        cycle,
        Err(StoreError::Rule(Error::DependencyCycle(_)))
    ));

    let out_of_range = store.write_plan(intent.id(), &who, &[draft("a", &[5])]);
    assert!(matches!(
        out_of_range,
        Err(StoreError::Rule(Error::UnknownStepPosition {
            step: 0,
            dependency: 5
        }))
    ));

    let untitled = store.write_plan(intent.id(), &who, &[draft(" ", &[])]);
    assert!(matches!(
        untitled,
        Err(StoreError::Rule(Error::EmptyField("step title")))
    ));

    let no_intent = store.write_plan(IntentId::new(99), &who, &[draft("a", &[])]);
    assert!(matches!(
        no_intent,
        Err(StoreError::NotFound {
            what: "intent",
            id: 99
        })
    ));

    assert_eq!(count(&store, "plans")?, 0);
    assert_eq!(count(&store, "steps")?, 0);
    assert!(matches!(
        store.plan(PlanId::new(1)),
        Err(StoreError::NotFound {
            what: "plan",
            id: 1
        })
    ));
    Ok(())
}

#[test]
fn schema_refuses_a_dependency_on_another_plans_step() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let a = store.write_plan(intent.id(), &claude()?, &[draft("a", &[])])?;
    let b = store.write_plan(intent.id(), &claude()?, &[draft("b", &[])])?;
    let direct = store.conn.execute(
        "INSERT INTO step_dependencies (step, depends_on) VALUES (?1, ?2)",
        params![to_db(step_ids(&a)[0])?, to_db(step_ids(&b)[0])?],
    );
    assert!(direct.is_err());
    Ok(())
}

// --- Runs ---------------------------------------------------------------------

#[test]
fn a_run_by_hand_and_a_run_by_an_agent_are_stored_the_same_way() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let by_hand = store.start_run(&ada()?, Some(" fix/typo "), None)?;
    let by_agent = store.start_run(&claude()?, Some("feat/x"), Some("session-1"))?;
    let bare = store.start_run(&claude()?, None, None)?;
    assert_eq!(by_hand.branch(), Some("fix/typo"));
    assert_eq!(by_hand.session(), None);
    assert_eq!(by_agent.session(), Some("session-1"));
    assert_eq!(bare.intent(), None);
    drop(store);

    let store = reopen(&db.path())?;
    assert_eq!(store.run(by_hand.id())?, by_hand);
    assert_eq!(store.runs()?, [by_hand, by_agent, bare]);
    Ok(())
}

#[test]
fn a_run_learns_what_it_works_on_later_and_the_latest_assignment_counts() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[draft("a", &[]), draft("b", &[0])],
    )?;
    let run = store.start_run(&claude()?, None, Some("s"))?;

    let assigned = store.assign_run(run.id(), intent.id(), None)?;
    assert_eq!(assigned.intent(), Some(intent.id()));
    assert_eq!(assigned.step(), None);

    let step = plan.steps()[1].id();
    let reassigned = store.assign_run(run.id(), intent.id(), Some(step))?;
    assert_eq!(reassigned.step(), Some(step));
    assert_eq!(reassigned.session(), Some("s"));
    drop(store);

    assert_eq!(reopen(&db.path())?.run(run.id())?, reassigned);
    Ok(())
}

#[test]
fn a_run_cannot_take_a_step_of_another_intent() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let mine = intent_with_criterion(&mut store)?;
    let other = intent_with_criterion(&mut store)?;
    let plan = store.write_plan(other.id(), &claude()?, &[draft("a", &[])])?;
    let foreign = plan.steps()[0].id();
    let run = store.start_run(&claude()?, None, None)?;

    let refused = store.assign_run(run.id(), mine.id(), Some(foreign));
    assert!(matches!(
        refused,
        Err(StoreError::Rule(Error::StepOutsideIntent { step, intent }))
            if step == foreign && intent == mine.id()
    ));
    assert_eq!(count(&store, "run_assignments")?, 0);

    // The schema refuses it too, for anything writing to the file directly.
    let direct = store.conn.execute(
        "INSERT INTO run_assignments (run, intent, step) VALUES (?1, ?2, ?3)",
        params![
            to_db(run.id().get())?,
            to_db(mine.id().get())?,
            to_db(foreign.get())?
        ],
    );
    assert!(direct.is_err());
    Ok(())
}

#[test]
fn a_refused_run_stores_nothing() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    assert!(matches!(
        store.start_run(&ada()?, Some(" "), None),
        Err(StoreError::Rule(Error::EmptyField("branch")))
    ));
    assert_eq!(count(&store, "runs")?, 0);

    let run = store.start_run(&ada()?, None, None)?;
    assert!(matches!(
        store.assign_run(RunId::new(9), intent.id(), None),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    assert!(matches!(
        store.assign_run(run.id(), IntentId::new(9), None),
        Err(StoreError::NotFound {
            what: "intent",
            id: 9
        })
    ));
    assert!(matches!(
        store.assign_run(run.id(), intent.id(), Some(StepId::new(9))),
        Err(StoreError::NotFound {
            what: "step",
            id: 9
        })
    ));
    assert_eq!(count(&store, "run_assignments")?, 0);
    Ok(())
}

#[test]
fn a_run_is_found_by_its_session_ended_and_picked_up_again() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    assert_eq!(store.run_for_session("s-1")?, None);
    let run = store.start_run(&claude()?, Some("feat/x"), Some("s-1"))?;
    store.start_run(&claude()?, None, Some("s-2"))?;
    assert_eq!(store.run_for_session("s-1")?, Some(run.clone()));

    let ended = store.end_run(run.id(), "prompt_input_exit")?;
    assert_eq!(ended.ended(), Some("prompt_input_exit"));
    assert!(matches!(
        store.end_run(run.id(), "again"),
        Err(StoreError::Rule(Error::RunAlreadyEnded(_)))
    ));
    drop(store);

    let mut store = reopen(&db.path())?;
    assert_eq!(store.run(run.id())?, ended);
    assert_eq!(store.run_for_session("s-1")?, Some(ended));

    let resumed = store.resume_run(run.id())?;
    assert_eq!(resumed.ended(), None);
    assert!(matches!(
        store.resume_run(run.id()),
        Err(StoreError::Rule(Error::RunNotEnded(_)))
    ));
    assert_eq!(store.run(run.id())?, resumed);
    assert_eq!(count(&store, "run_events")?, 2);
    Ok(())
}

#[test]
fn a_refused_run_event_stores_nothing_and_events_are_append_only() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let run = store.start_run(&claude()?, None, Some("s"))?;
    assert!(matches!(
        store.end_run(run.id(), " "),
        Err(StoreError::Rule(Error::EmptyField("reason")))
    ));
    assert!(matches!(
        store.end_run(RunId::new(9), "x"),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    assert_eq!(count(&store, "run_events")?, 0);

    store.end_run(run.id(), "other")?;
    for sql in [
        "UPDATE run_events SET reason = reason",
        "DELETE FROM run_events",
    ] {
        assert!(
            store.conn.execute(sql, []).is_err(),
            "{sql} should be refused"
        );
    }
    // The schema refuses an end without a reason and a resume with one.
    for sql in [
        "INSERT INTO run_events (run, kind) VALUES (1, 'ended')",
        "INSERT INTO run_events (run, kind, reason) VALUES (1, 'resumed', 'x')",
        "INSERT INTO run_events (run, kind, reason) VALUES (1, 'paused', 'x')",
    ] {
        assert!(
            store.conn.execute(sql, []).is_err(),
            "{sql} should be refused"
        );
    }
    Ok(())
}

// --- Proofs -------------------------------------------------------------------

#[test]
fn the_store_grants_the_level_and_recomputes_it_on_load() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    let proof = store.attach_proof(proposal(&intent, Level::T4, test_evidence())?)?;
    assert_eq!(proof.claimed_level(), Level::T4);
    assert_eq!(proof.level(), Level::T2);
    assert_eq!(proof.commit(), &sha()?);
    drop(store);

    let store = reopen(&db.path())?;
    let loaded = store.proof(proof.id())?;
    assert_eq!(loaded, proof);
    assert_eq!(loaded.level(), Level::T2);
    assert_eq!(store.proofs_for(intent.criteria()[0].id())?, [proof]);
    Ok(())
}

#[test]
fn the_files_a_proof_depends_on_round_trip() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    let mut p = proposal(&intent, Level::T2, test_evidence())?;
    p.covers = vec![
        RepoPath::parse("crates/core/src/plan.rs")?,
        RepoPath::parse("crates/cli/")?,
        RepoPath::parse("crates/core/src/plan.rs")?,
    ];
    let proof = store.attach_proof(p)?;
    let covers: Vec<_> = proof.covers().iter().map(RepoPath::as_str).collect();
    assert_eq!(covers, ["crates/cli", "crates/core/src/plan.rs"]);
    drop(store);

    let store = reopen(&db.path())?;
    assert_eq!(store.proof(proof.id())?, proof);
    assert_eq!(count(&store, "proof_paths")?, 2);
    for sql in [
        "UPDATE proof_paths SET path = path",
        "DELETE FROM proof_paths",
    ] {
        assert!(
            store.conn.execute(sql, []).is_err(),
            "{sql} should be refused"
        );
    }
    Ok(())
}

#[test]
fn no_column_holds_a_granted_level() -> TestResult {
    let store = SqliteStore::open_in_memory()?;
    let columns: Vec<String> = store
        .conn
        .prepare("SELECT name FROM pragma_table_info('proofs')")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    assert!(columns.contains(&"claimed_level".to_string()));
    assert_eq!(columns.iter().filter(|c| c.contains("level")).count(), 1);
    Ok(())
}

#[test]
fn every_kind_of_evidence_round_trips() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let feature = intent_with_criterion(&mut store)?;
    let fix = store.propose_intent(IntentKind::Fix, "Fix crash", "It crashes", &ada()?)?;
    let fix = store.propose_criterion(fix.id(), "No crash on empty input", &ada()?)?;
    let cases = [
        (
            &feature,
            Evidence::Claim {
                note: "done".into(),
            },
            Level::T0,
        ),
        (
            &feature,
            Evidence::CodeCitation {
                location: "crates/core/src/plan.rs:42".into(),
                explanation: "the loop refuses cycles".into(),
            },
            Level::T1,
        ),
        (&feature, test_evidence(), Level::T2),
        (
            &fix,
            Evidence::FixConfirmed {
                failing_test: "regression_empty_input".into(),
            },
            Level::T4,
        ),
    ];
    for (intent, evidence, expected) in cases {
        let proof = store.attach_proof(proposal(intent, Level::T4, evidence.clone())?)?;
        assert_eq!(proof.level(), expected);
        let loaded = store.proof(proof.id())?;
        assert_eq!(loaded.evidence(), [evidence]);
        assert_eq!(loaded, proof);
    }
    Ok(())
}

#[test]
fn someone_else_raises_a_proof_and_the_raise_is_stored() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let intent = intent_with_criterion(&mut store)?;
    let proof = store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;
    let checker = Actor::agent("checker")?;

    let raised = store.raise_proof(proof.id(), reproduction(), &checker)?;
    assert_eq!(raised.level(), Level::T3);
    assert_eq!(raised.raised_by(), [checker]);
    drop(store);

    let loaded = reopen(&db.path())?.proof(proof.id())?;
    assert_eq!(loaded, raised);
    assert_eq!(loaded.level(), Level::T3);
    Ok(())
}

#[test]
fn an_author_cannot_raise_its_own_proof_through_the_store_or_the_schema() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let proof = store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;

    let own = store.raise_proof(proof.id(), reproduction(), &claude()?);
    assert!(matches!(own, Err(StoreError::Rule(Error::SelfRaise))));
    assert_eq!(count(&store, "proof_evidence")?, 1);

    let author = actor_id(&store.conn, &claude()?)?;
    let direct = store.conn.execute(
        "INSERT INTO proof_evidence (proof, kind, detail, added_by)
         VALUES (?1, 'reproduction', 'trust me', ?2)",
        params![to_db(proof.id().get())?, author],
    );
    assert!(direct.is_err());
    assert_eq!(count(&store, "proof_evidence")?, 1);
    assert_eq!(store.proof(proof.id())?.level(), Level::T2);
    Ok(())
}

#[test]
fn schema_refuses_first_evidence_from_someone_other_than_the_author() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let author = actor_id(&store.conn, &claude()?)?;
    let other = actor_id(&store.conn, &ada()?)?;
    store.conn.execute(
        "INSERT INTO proofs (id, criterion, commit_sha, verdict, claimed_level, author)
         VALUES (1, ?1, ?2, 'established', 'T2', ?3)",
        params![
            to_db(intent.criteria()[0].id().get())?,
            sha()?.as_str(),
            author
        ],
    )?;
    let direct = store.conn.execute(
        "INSERT INTO proof_evidence (proof, kind, detail, added_by) VALUES (1, 'test', 't', ?1)",
        [other],
    );
    assert!(direct.is_err());
    // A proof left without evidence is reported, not loaded as "Claimed".
    assert!(matches!(
        store.proof(ProofId::new(1)),
        Err(StoreError::Corrupt(_))
    ));
    Ok(())
}

#[test]
fn a_refused_proof_stores_nothing() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;

    let self_check = store.attach_proof(proposal(&intent, Level::T3, reproduction())?);
    assert!(matches!(
        self_check,
        Err(StoreError::Rule(Error::IndependentCheckRequired))
    ));

    let fix_on_feature = store.attach_proof(proposal(
        &intent,
        Level::T4,
        Evidence::FixConfirmed {
            failing_test: "t".into(),
        },
    )?);
    assert!(matches!(
        fix_on_feature,
        Err(StoreError::Rule(Error::FixLevelOnFeature))
    ));

    let empty = store.attach_proof(proposal(
        &intent,
        Level::T2,
        Evidence::Test { name: "".into() },
    )?);
    assert!(matches!(
        empty,
        Err(StoreError::Rule(Error::EmptyField("test name")))
    ));

    let mut unknown = proposal(&intent, Level::T2, test_evidence())?;
    unknown.criterion = CriterionId::new(99);
    assert!(matches!(
        store.attach_proof(unknown),
        Err(StoreError::NotFound {
            what: "criterion",
            id: 99
        })
    ));
    assert!(matches!(
        store.proofs_for(CriterionId::new(99)),
        Err(StoreError::NotFound {
            what: "criterion",
            id: 99
        })
    ));
    assert!(matches!(
        store.raise_proof(ProofId::new(9), reproduction(), &ada()?),
        Err(StoreError::NotFound {
            what: "proof",
            id: 9
        })
    ));

    assert_eq!(count(&store, "proofs")?, 0);
    assert_eq!(count(&store, "proof_evidence")?, 0);
    Ok(())
}

#[test]
fn schema_refuses_an_abbreviated_or_uppercase_commit() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let author = actor_id(&store.conn, &claude()?)?;
    for bad in ["abc1234".to_string(), "AB".repeat(20), "zz".repeat(20)] {
        let direct = store.conn.execute(
            "INSERT INTO proofs (criterion, commit_sha, verdict, claimed_level, author)
             VALUES (?1, ?2, 'established', 'T0', ?3)",
            params![to_db(intent.criteria()[0].id().get())?, bad, author],
        );
        assert!(direct.is_err(), "{bad} should be refused");
    }
    Ok(())
}

// --- Schema -------------------------------------------------------------------

#[test]
fn new_facts_cannot_be_updated_or_deleted() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    let intent = intent_with_criterion(&mut store)?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[draft("a", &[]), draft("b", &[0])],
    )?;
    let run = store.start_run(&claude()?, Some("b"), None)?;
    store.assign_run(run.id(), intent.id(), Some(plan.steps()[0].id()))?;
    store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;
    for (table, column) in [
        ("plans", "intent"),
        ("steps", "title"),
        ("step_dependencies", "step"),
        ("runs", "branch"),
        ("run_assignments", "intent"),
        ("proofs", "verdict"),
        ("proof_evidence", "detail"),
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
fn a_version_1_database_is_upgraded_and_keeps_its_data() -> TestResult {
    let db = TempDb::new()?;
    {
        // What a database written before this change looks like.
        let raw = Connection::open(db.path())?;
        raw.execute_batch(MIGRATIONS[0])?;
        raw.pragma_update(None, "user_version", 1)?;
        raw.execute_batch(
            "INSERT INTO actors (id, kind, name) VALUES (1, 'person', 'Ada');
             INSERT INTO intents (id, kind, title, reason, proposed_by)
                 VALUES (1, 'feature', 'Old intent', 'Because', 1);
             INSERT INTO criteria (id, intent, statement, proposed_by)
                 VALUES (1, 1, 'Still here', 1);
             INSERT INTO intent_approvals (intent, last_criterion, approved_by)
                 VALUES (1, 1, 1);",
        )?;
    }
    let mut store = SqliteStore::open(db.path())?;
    assert_eq!(schema_version(&store.conn)? as usize, MIGRATIONS.len());
    let intent = store.intent(IntentId::new(1))?;
    assert_eq!(intent.title(), "Old intent");
    assert!(intent.is_approved());
    // And the new tables work on it.
    let plan = store.write_plan(intent.id(), &ada()?, &[draft("a", &[])])?;
    assert_eq!(store.plan(plan.id())?, plan);
    Ok(())
}

// --- Chores and the rebuilt intents table --------------------------------------

#[test]
fn a_chore_is_stored_and_cannot_reach_fix_confirmed() -> TestResult {
    let db = TempDb::new()?;
    let mut store = SqliteStore::open(db.path())?;
    let chore = store.propose_intent(
        IntentKind::Chore,
        "Rename helpers",
        "Clearer names",
        &ada()?,
    )?;
    let chore = store.propose_criterion(chore.id(), "No behaviour changes", &ada()?)?;
    drop(store);

    let mut store = reopen(&db.path())?;
    assert_eq!(store.intent(chore.id())?.kind(), IntentKind::Chore);
    let fix_level = store.attach_proof(proposal(
        &chore,
        Level::T4,
        Evidence::FixConfirmed {
            failing_test: "t".into(),
        },
    )?);
    assert!(matches!(
        fix_level,
        Err(StoreError::Rule(Error::FixLevelOnFeature))
    ));
    Ok(())
}

#[test]
fn the_schema_still_refuses_an_unknown_kind_and_keeps_intents_append_only() -> TestResult {
    let mut store = SqliteStore::open_in_memory()?;
    intent_with_criterion(&mut store)?;
    let actor = actor_id(&store.conn, &ada()?)?;
    let unknown = store.conn.execute(
        "INSERT INTO intents (kind, title, reason, proposed_by) VALUES ('epic', 't', 'r', ?1)",
        [actor],
    );
    assert!(unknown.is_err());
    for sql in ["UPDATE intents SET title = title", "DELETE FROM intents"] {
        assert!(
            store.conn.execute(sql, []).is_err(),
            "{sql} should be refused"
        );
    }
    Ok(())
}

#[test]
fn a_version_4_database_with_data_in_every_table_survives_the_rebuild() -> TestResult {
    let db = TempDb::new()?;
    let sha = "ab".repeat(20);
    {
        // A database as version 4 left it, with rows that refer to an intent
        // from every table that can.
        let raw = Connection::open(db.path())?;
        for sql in &MIGRATIONS[..4] {
            raw.execute_batch(sql)?;
        }
        raw.pragma_update(None, "user_version", 4)?;
        raw.execute_batch(&format!(
            "INSERT INTO actors (id, kind, name) VALUES (1, 'person', 'Ada'), (2, 'agent', 'claude');
             INSERT INTO intents (id, kind, title, reason, proposed_by)
                 VALUES (1, 'fix', 'Old fix', 'Because', 2);
             INSERT INTO criteria (id, intent, statement, proposed_by) VALUES (1, 1, 'Holds', 2);
             INSERT INTO intent_approvals (intent, last_criterion, approved_by) VALUES (1, 1, 1);
             INSERT INTO plans (id, intent, author) VALUES (1, 1, 2);
             INSERT INTO steps (id, plan, position, title) VALUES (1, 1, 0, 'Do it');
             INSERT INTO runs (id, author, branch, session) VALUES (1, 2, 'fix/x', 's-1');
             INSERT INTO run_assignments (run, intent, step) VALUES (1, 1, 1);
             INSERT INTO run_events (run, kind, reason) VALUES (1, 'ended', 'other');
             INSERT INTO proofs (id, criterion, commit_sha, verdict, claimed_level, author)
                 VALUES (1, 1, '{sha}', 'established', 'T4', 2);
             INSERT INTO proof_evidence (proof, kind, detail, added_by)
                 VALUES (1, 'fix_confirmed', 'regression_1', 2);
             INSERT INTO proof_paths (proof, path) VALUES (1, 'src');"
        ))?;
    }

    let mut store = SqliteStore::open(db.path())?;
    assert_eq!(schema_version(&store.conn)? as usize, MIGRATIONS.len());
    let dangling: i64 =
        store
            .conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
    assert_eq!(dangling, 0);

    let intent = store.intent(IntentId::new(1))?;
    assert_eq!(intent.kind(), IntentKind::Fix);
    assert!(intent.is_approved());
    assert_eq!(store.plans_for(intent.id())?.len(), 1);
    let run = store.run(RunId::new(1))?;
    assert_eq!(run.intent(), Some(intent.id()));
    assert_eq!(run.ended(), Some("other"));
    let proof = store.proof(ProofId::new(1))?;
    assert_eq!(proof.level(), Level::T4);
    assert_eq!(proof.covers().len(), 1);

    // References are enforced again, and new rows can point at old intents.
    let orphan = store.conn.execute(
        "INSERT INTO criteria (intent, statement, proposed_by) VALUES (999, 's', 1)",
        [],
    );
    assert!(orphan.is_err());
    store.propose_criterion(intent.id(), "One more", &ada()?)?;
    store.propose_intent(IntentKind::Chore, "Tidy", "Upkeep", &ada()?)?;
    assert_eq!(store.intents()?.len(), 2);
    Ok(())
}
