//! Every domain object survives the trip domain → wire → JSON → wire →
//! domain, and data the domain would refuse is refused on the way back.

use serde::Serialize;
use serde::de::DeserializeOwned;
use tramed_api::InvalidData;
use tramed_core::{
    Actor, CommitSha, CriterionId, DecisionId, Error, Evidence, IntentId, IntentKind, Level,
    PlanId, ProofId, ProofProposal, RepoPath, RunId, SignalId, StepId, Verdict,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const RECORDED: tramed_core::Moment = tramed_core::Moment::from_unix_seconds(1_800_000_000);

fn ada() -> Result<Actor, Error> {
    Actor::person("Ada")
}

fn claude() -> Result<Actor, Error> {
    Actor::agent("claude-code")
}

fn checker() -> Result<Actor, Error> {
    Actor::agent("checker")
}

/// Sends a domain object through JSON and back.
fn round_trip<W, D>(domain: &D) -> Result<D, Box<dyn std::error::Error>>
where
    W: for<'a> From<&'a D> + Serialize + DeserializeOwned,
    D: TryFrom<W, Error = InvalidData>,
{
    let json = serde_json::to_string(&W::from(domain))?;
    let wire: W = serde_json::from_str(&json)?;
    Ok(D::try_from(wire)?)
}

/// Decodes JSON as the wire type `W` and tries to make the domain object.
fn receive<W, D>(json: &str) -> Result<Result<D, InvalidData>, serde_json::Error>
where
    W: DeserializeOwned,
    D: TryFrom<W, Error = InvalidData>,
{
    Ok(D::try_from(serde_json::from_str::<W>(json)?))
}

fn approved_intent() -> Result<tramed_core::Intent, Error> {
    let mut intent = tramed_core::Intent::propose(
        IntentId::new(3),
        IntentKind::Fix,
        "Guests can check out",
        "Half of the carts are abandoned at sign-up",
        claude()?,
    )?;
    intent.propose_criterion(CriterionId::new(7), "No account is created", claude()?)?;
    intent.propose_criterion(CriterionId::new(8), "The order is emailed", ada()?)?;
    intent.approve(&ada()?)?;
    Ok(intent)
}

fn proposal(evidence: Evidence, claimed_level: Level) -> Result<ProofProposal, Error> {
    Ok(ProofProposal {
        criterion: CriterionId::new(7),
        commit: CommitSha::parse(SHA)?,
        verdict: Verdict::Established,
        claimed_level,
        evidence,
        covers: vec![
            RepoPath::parse("crates/shop/src")?,
            RepoPath::parse("README.md")?,
        ],
        author: claude()?,
    })
}

fn test_evidence() -> Evidence {
    Evidence::Test {
        name: "guest_checkout_creates_no_account".to_owned(),
    }
}

// --- Round trips ---------------------------------------------------------

#[test]
fn actors_of_every_kind_round_trip() -> TestResult {
    for actor in [ada()?, claude()?, Actor::integration("ci")?] {
        assert_eq!(round_trip::<tramed_api::Actor, _>(&actor)?, actor);
    }
    Ok(())
}

#[test]
fn a_signal_round_trips() -> TestResult {
    let signal = tramed_core::Signal::file(SignalId::new(4), "Checkout is slow", claude()?)?;
    assert_eq!(round_trip::<tramed_api::Signal, _>(&signal)?, signal);
    Ok(())
}

#[test]
fn a_decision_round_trips() -> TestResult {
    let decision = tramed_core::Decision::record(
        DecisionId::new(2),
        "Storage",
        "Postgres on the server",
        "A second SQL backend tests the trait",
        ada()?,
    )?;
    assert_eq!(round_trip::<tramed_api::Decision, _>(&decision)?, decision);
    Ok(())
}

#[test]
fn a_pending_intent_without_criteria_round_trips() -> TestResult {
    let intent = tramed_core::Intent::propose(
        IntentId::new(1),
        IntentKind::Chore,
        "Tidy the CI",
        "It is slow",
        ada()?,
    )?;
    assert_eq!(round_trip::<tramed_api::Intent, _>(&intent)?, intent);
    Ok(())
}

#[test]
fn an_approved_intent_round_trips_with_its_criteria_and_approver() -> TestResult {
    let intent = approved_intent()?;
    let back = round_trip::<tramed_api::Intent, _>(&intent)?;
    assert_eq!(back, intent);
    assert!(back.is_approved());
    Ok(())
}

#[test]
fn an_intent_waiting_again_after_a_new_criterion_round_trips_as_pending() -> TestResult {
    let mut intent = approved_intent()?;
    intent.propose_criterion(CriterionId::new(9), "Added later", claude()?)?;
    let back = round_trip::<tramed_api::Intent, _>(&intent)?;
    assert_eq!(back, intent);
    assert!(!back.is_approved());
    Ok(())
}

#[test]
fn a_plan_round_trips_with_its_dependencies() -> TestResult {
    let plan = tramed_core::Plan::new(
        PlanId::new(5),
        IntentId::new(3),
        claude()?,
        vec![
            tramed_core::Step::new(StepId::new(11), "Form", [])?,
            tramed_core::Step::new(StepId::new(12), "Email", [StepId::new(11)])?,
            tramed_core::Step::new(StepId::new(13), "Docs", [StepId::new(11), StepId::new(12)])?,
        ],
    )?;
    assert_eq!(round_trip::<tramed_api::Plan, _>(&plan)?, plan);
    Ok(())
}

#[test]
fn a_step_draft_round_trips() -> TestResult {
    let draft = tramed_core::StepDraft {
        title: "Email".to_owned(),
        depends_on: vec![0, 2],
    };
    let json = serde_json::to_string(&tramed_api::StepDraft::from(&draft))?;
    let back: tramed_core::StepDraft = serde_json::from_str::<tramed_api::StepDraft>(&json)?.into();
    assert_eq!(back, draft);
    Ok(())
}

#[test]
fn a_run_round_trips_at_every_stage() -> TestResult {
    let bare = tramed_core::Run::start(RunId::new(2), claude()?);
    let assigned = bare
        .clone()
        .for_work(IntentId::new(3), Some(StepId::new(11)))
        .on_branch("feat/guest-checkout")?
        .in_session("session-abc")?;
    let without_step = bare.clone().for_work(IntentId::new(3), None);
    let ended = assigned.clone().end("the session ended")?;
    let by_hand = tramed_core::Run::start(RunId::new(6), ada()?).on_branch("fix/typo")?;
    for run in [bare, assigned, without_step, ended, by_hand] {
        assert_eq!(round_trip::<tramed_api::Run, _>(&run)?, run);
    }
    Ok(())
}

#[test]
fn a_proof_proposal_round_trips() -> TestResult {
    let proposal = proposal(test_evidence(), Level::T2)?;
    assert_eq!(
        round_trip::<tramed_api::ProofProposal, _>(&proposal)?,
        proposal
    );
    Ok(())
}

#[test]
fn a_proof_round_trips_with_every_kind_of_first_evidence() -> TestResult {
    let evidence = [
        Evidence::Claim {
            note: "done".to_owned(),
        },
        Evidence::CodeCitation {
            location: "crates/shop/src/checkout.rs:40".to_owned(),
            explanation: "the guest branch returns before the insert".to_owned(),
        },
        test_evidence(),
        Evidence::FixConfirmed {
            failing_test: "guest_order_used_to_create_an_account".to_owned(),
        },
    ];
    for evidence in evidence {
        let level = evidence.supports();
        let proof = tramed_core::Proof::accept(
            ProofId::new(9),
            proposal(evidence, level)?,
            IntentKind::Fix,
            RECORDED,
        )?;
        assert_eq!(round_trip::<tramed_api::Proof, _>(&proof)?, proof);
    }
    Ok(())
}

#[test]
fn a_proof_keeps_the_granted_level_when_the_author_claimed_more() -> TestResult {
    let proof = tramed_core::Proof::accept(
        ProofId::new(9),
        proposal(test_evidence(), Level::T4)?,
        IntentKind::Feature,
        RECORDED,
    )?;
    let back = round_trip::<tramed_api::Proof, _>(&proof)?;
    assert_eq!(back.claimed_level(), Level::T4);
    assert_eq!(back.level(), Level::T2);
    assert_eq!(back, proof);
    Ok(())
}

#[test]
fn a_raised_proof_round_trips_with_who_raised_it() -> TestResult {
    let mut proof = tramed_core::Proof::accept(
        ProofId::new(9),
        proposal(test_evidence(), Level::T2)?,
        IntentKind::Fix,
        RECORDED,
    )?;
    proof.raise(
        Evidence::Reproduction {
            report: "ran the checkout as a guest, no account row".to_owned(),
        },
        &checker()?,
        IntentKind::Fix,
    )?;
    proof.raise(
        Evidence::FixConfirmed {
            failing_test: "guest_order_used_to_create_an_account".to_owned(),
        },
        &ada()?,
        IntentKind::Fix,
    )?;
    let back = round_trip::<tramed_api::Proof, _>(&proof)?;
    assert_eq!(back, proof);
    assert_eq!(back.level(), Level::T4);
    assert_eq!(back.raised_by(), [checker()?, ada()?]);
    Ok(())
}

// --- The shape on the wire -----------------------------------------------

#[test]
fn an_intent_has_this_json_shape() -> TestResult {
    let json = serde_json::to_value(tramed_api::Intent::from(&approved_intent()?))?;
    let expected = serde_json::json!({
        "id": 3,
        "kind": "fix",
        "title": "Guests can check out",
        "reason": "Half of the carts are abandoned at sign-up",
        "proposed_by": { "kind": "agent", "name": "claude-code" },
        "criteria": [
            { "id": 7, "statement": "No account is created",
              "proposed_by": { "kind": "agent", "name": "claude-code" } },
            { "id": 8, "statement": "The order is emailed",
              "proposed_by": { "kind": "person", "name": "Ada" } }
        ],
        "approved_by": { "kind": "person", "name": "Ada" }
    });
    assert_eq!(json, expected);
    Ok(())
}

#[test]
fn a_proof_has_this_json_shape() -> TestResult {
    let mut proof = tramed_core::Proof::accept(
        ProofId::new(9),
        proposal(test_evidence(), Level::T2)?,
        IntentKind::Feature,
        RECORDED,
    )?;
    proof.raise(
        Evidence::Reproduction {
            report: "reproduced".to_owned(),
        },
        &checker()?,
        IntentKind::Feature,
    )?;
    let json = serde_json::to_value(tramed_api::Proof::from(&proof))?;
    let expected = serde_json::json!({
        "id": 9,
        "criterion": 7,
        "commit": SHA,
        "verdict": "established",
        "claimed_level": "T2",
        "level": "T3",
        "evidence": [
            { "kind": "test", "name": "guest_checkout_creates_no_account" },
            { "kind": "reproduction", "report": "reproduced" }
        ],
        "covers": ["README.md", "crates/shop/src"],
        "author": { "kind": "agent", "name": "claude-code" },
        "raised_by": [{ "kind": "agent", "name": "checker" }],
        "recorded_at": 1_800_000_000_u64
    });
    assert_eq!(json, expected);
    Ok(())
}

#[test]
fn a_run_leaves_out_what_is_not_known() -> TestResult {
    let run = tramed_core::Run::start(RunId::new(2), claude()?);
    let json = serde_json::to_value(tramed_api::Run::from(&run))?;
    let expected = serde_json::json!({
        "id": 2,
        "author": { "kind": "agent", "name": "claude-code" }
    });
    assert_eq!(json, expected);
    Ok(())
}

#[test]
fn a_field_this_version_does_not_know_is_ignored() -> TestResult {
    let json =
        r#"{"id":4,"summary":"Slow","source":{"kind":"person","name":"Ada"},"added_later":true}"#;
    let signal: tramed_core::Signal = receive::<tramed_api::Signal, _>(json)??;
    assert_eq!(signal.summary(), "Slow");
    Ok(())
}

// --- Refusals -------------------------------------------------------------

#[test]
fn an_unknown_code_is_not_decoded() {
    let actor = r#"{"kind":"robot","name":"x"}"#;
    assert!(serde_json::from_str::<tramed_api::Actor>(actor).is_err());
    let evidence = r#"{"kind":"hunch","note":"x"}"#;
    assert!(serde_json::from_str::<tramed_api::Evidence>(evidence).is_err());
    assert!(serde_json::from_str::<tramed_api::Level>(r#""T9""#).is_err());
    assert!(serde_json::from_str::<tramed_api::Verdict>(r#""done""#).is_err());
}

#[test]
fn an_empty_text_is_refused() -> TestResult {
    let actor = r#"{"kind":"person","name":"  "}"#;
    assert_eq!(
        receive::<tramed_api::Actor, tramed_core::Actor>(actor)?,
        Err(InvalidData::Rule(Error::EmptyField("actor name")))
    );
    let signal = r#"{"id":1,"summary":"","source":{"kind":"person","name":"Ada"}}"#;
    assert_eq!(
        receive::<tramed_api::Signal, tramed_core::Signal>(signal)?,
        Err(InvalidData::Rule(Error::EmptyField("summary")))
    );
    Ok(())
}

fn intent_json(criteria: &str, approved_by: &str) -> String {
    format!(
        r#"{{"id":3,"kind":"feature","title":"T","reason":"R",
            "proposed_by":{{"kind":"agent","name":"claude"}},
            "criteria":{criteria},"approved_by":{approved_by}}}"#
    )
}

const ONE_CRITERION: &str =
    r#"[{"id":7,"statement":"S","proposed_by":{"kind":"agent","name":"claude"}}]"#;

#[test]
fn an_intent_approved_by_an_agent_is_refused() -> TestResult {
    let json = intent_json(ONE_CRITERION, r#"{"kind":"agent","name":"claude"}"#);
    assert_eq!(
        receive::<tramed_api::Intent, tramed_core::Intent>(&json)?,
        Err(InvalidData::Rule(Error::NotAPerson {
            action: "approve an intent"
        }))
    );
    Ok(())
}

#[test]
fn an_intent_approved_without_criteria_is_refused() -> TestResult {
    let json = intent_json("[]", r#"{"kind":"person","name":"Ada"}"#);
    assert_eq!(
        receive::<tramed_api::Intent, tramed_core::Intent>(&json)?,
        Err(InvalidData::Rule(Error::NoCriteria))
    );
    Ok(())
}

#[test]
fn an_intent_with_the_same_criterion_twice_is_refused() -> TestResult {
    let twice = format!(
        "[{0},{0}]",
        ONE_CRITERION.trim_start_matches('[').trim_end_matches(']')
    );
    let json = intent_json(&twice, "null");
    assert_eq!(
        receive::<tramed_api::Intent, tramed_core::Intent>(&json)?,
        Err(InvalidData::Rule(Error::DuplicateCriterion(
            CriterionId::new(7)
        )))
    );
    Ok(())
}

#[test]
fn a_plan_with_a_cycle_or_a_missing_dependency_is_refused() -> TestResult {
    let plan = |steps: &str| {
        format!(
            r#"{{"id":5,"intent":3,"author":{{"kind":"agent","name":"claude"}},"steps":{steps}}}"#
        )
    };
    let cycle =
        plan(r#"[{"id":1,"title":"A","depends_on":[2]},{"id":2,"title":"B","depends_on":[1]}]"#);
    assert_eq!(
        receive::<tramed_api::Plan, tramed_core::Plan>(&cycle)?,
        Err(InvalidData::Rule(Error::DependencyCycle(StepId::new(1))))
    );
    let missing = plan(r#"[{"id":1,"title":"A","depends_on":[9]}]"#);
    assert_eq!(
        receive::<tramed_api::Plan, tramed_core::Plan>(&missing)?,
        Err(InvalidData::Rule(Error::UnknownDependency {
            step: StepId::new(1),
            dependency: StepId::new(9)
        }))
    );
    Ok(())
}

#[test]
fn a_run_with_a_step_but_no_intent_is_refused() -> TestResult {
    let json = r#"{"id":2,"author":{"kind":"agent","name":"claude"},"step":11}"#;
    assert!(matches!(
        receive::<tramed_api::Run, tramed_core::Run>(json)?,
        Err(InvalidData::Inconsistent(_))
    ));
    Ok(())
}

#[test]
fn a_run_with_an_empty_branch_is_refused() -> TestResult {
    let json = r#"{"id":2,"author":{"kind":"agent","name":"claude"},"branch":" "}"#;
    assert_eq!(
        receive::<tramed_api::Run, tramed_core::Run>(json)?,
        Err(InvalidData::Rule(Error::EmptyField("branch")))
    );
    Ok(())
}

/// A proof as JSON, with the parts the refusal tests vary.
fn proof_json(commit: &str, level: &str, evidence: &str, raised_by: &str, covers: &str) -> String {
    format!(
        r#"{{"id":9,"criterion":7,"commit":"{commit}","verdict":"established",
            "claimed_level":"T4","level":"{level}","evidence":{evidence},
            "covers":{covers},"author":{{"kind":"agent","name":"claude"}},
            "raised_by":{raised_by},"recorded_at":1800000000}}"#
    )
}

const TEST: &str = r#"{"kind":"test","name":"t"}"#;
const REPRODUCTION: &str = r#"{"kind":"reproduction","report":"r"}"#;

fn receive_proof(json: &str) -> Result<Result<tramed_core::Proof, InvalidData>, serde_json::Error> {
    receive::<tramed_api::Proof, tramed_core::Proof>(json)
}

#[test]
fn a_proof_that_states_a_level_its_evidence_does_not_support_is_refused() -> TestResult {
    let honest = proof_json(SHA, "T2", &format!("[{TEST}]"), "[]", "[]");
    assert_eq!(receive_proof(&honest)??.level(), Level::T2);
    let inflated = proof_json(SHA, "T3", &format!("[{TEST}]"), "[]", "[]");
    assert!(matches!(
        receive_proof(&inflated)?,
        Err(InvalidData::Inconsistent(_))
    ));
    Ok(())
}

#[test]
fn a_proof_raised_by_its_own_author_is_refused() -> TestResult {
    let json = proof_json(
        SHA,
        "T3",
        &format!("[{TEST},{REPRODUCTION}]"),
        r#"[{"kind":"agent","name":"claude"}]"#,
        "[]",
    );
    assert_eq!(
        receive_proof(&json)?,
        Err(InvalidData::Rule(Error::SelfRaise))
    );
    Ok(())
}

#[test]
fn a_proof_whose_first_evidence_is_a_reproduction_is_refused() -> TestResult {
    let json = proof_json(SHA, "T3", &format!("[{REPRODUCTION}]"), "[]", "[]");
    assert_eq!(
        receive_proof(&json)?,
        Err(InvalidData::Rule(Error::IndependentCheckRequired))
    );
    Ok(())
}

#[test]
fn a_proof_without_evidence_or_without_who_raised_it_is_refused() -> TestResult {
    let empty = proof_json(SHA, "T0", "[]", "[]", "[]");
    assert!(matches!(
        receive_proof(&empty)?,
        Err(InvalidData::Inconsistent(_))
    ));
    let nobody = proof_json(SHA, "T3", &format!("[{TEST},{REPRODUCTION}]"), "[]", "[]");
    assert!(matches!(
        receive_proof(&nobody)?,
        Err(InvalidData::Inconsistent(_))
    ));
    Ok(())
}

#[test]
fn a_proof_with_a_bad_commit_or_path_is_refused() -> TestResult {
    let short = proof_json("abc123", "T2", &format!("[{TEST}]"), "[]", "[]");
    assert_eq!(
        receive_proof(&short)?,
        Err(InvalidData::Rule(Error::InvalidCommitSha(
            "abc123".to_owned()
        )))
    );
    let outside = proof_json(SHA, "T2", &format!("[{TEST}]"), "[]", r#"["../secrets"]"#);
    assert_eq!(
        receive_proof(&outside)?,
        Err(InvalidData::Rule(Error::InvalidPath(
            "../secrets".to_owned()
        )))
    );
    Ok(())
}

#[test]
fn a_proof_with_empty_evidence_text_is_refused() -> TestResult {
    let json = proof_json(SHA, "T2", r#"[{"kind":"test","name":""}]"#, "[]", "[]");
    assert_eq!(
        receive_proof(&json)?,
        Err(InvalidData::Rule(Error::EmptyField("test name")))
    );
    Ok(())
}

#[test]
fn a_proof_proposal_with_a_bad_commit_is_refused() -> TestResult {
    let json = r#"{"criterion":7,"commit":"nope","verdict":"owed","claimed_level":"T0",
        "evidence":{"kind":"claim","note":"n"},"author":{"kind":"agent","name":"claude"}}"#;
    assert_eq!(
        receive::<tramed_api::ProofProposal, tramed_core::ProofProposal>(json)?,
        Err(InvalidData::Rule(Error::InvalidCommitSha(
            "nope".to_owned()
        )))
    );
    Ok(())
}

// --- The snapshot ------------------------------------------------------------

/// A snapshot as a store gives it: one approved intent with two criteria,
/// the first one tested.
fn recorded_snapshot() -> Result<tramed_core::snapshot::Snapshot, Box<dyn std::error::Error>> {
    use tramed_core::snapshot::{IntentEntry, Snapshot};
    let proof = tramed_core::Proof::accept(
        ProofId::new(9),
        proposal(test_evidence(), Level::T2)?,
        IntentKind::Fix,
        RECORDED,
    )?;
    let run = tramed_core::Run::start(RunId::new(4), claude()?).in_session("s1")?;
    Ok(Snapshot::recorded(
        "storefront",
        vec![IntentEntry::recorded(approved_intent()?, None)],
        vec![proof],
        vec![run],
        vec![tramed_core::Decision::record(
            DecisionId::new(1),
            "Storage",
            "Postgres",
            "Shared",
            claude()?,
        )?],
        vec![tramed_core::Signal::file(SignalId::new(2), "Slow", ada()?)?],
    ))
}

#[test]
fn a_recorded_snapshot_round_trips_with_what_is_absent_still_absent() -> TestResult {
    let snapshot = recorded_snapshot()?;
    let back = round_trip::<tramed_api::snapshot::Snapshot, _>(&snapshot)?;
    assert_eq!(back, snapshot);
    assert_eq!(back.proposals, None);
    assert_eq!(back.intents[0].origin, None);
    assert_eq!(back.runs[0].activity, None);
    Ok(())
}

#[test]
fn a_snapshot_states_each_criterion_with_the_commit_and_date_of_its_proof() -> TestResult {
    let wire = tramed_api::snapshot::Snapshot::from(&recorded_snapshot()?);
    assert_eq!(
        serde_json::to_value(&wire.criteria)?,
        serde_json::json!([
            {
                "criterion": 7,
                "verdict": "established",
                "level": "T2",
                "decided_by": { "proof": 9, "commit": SHA, "recorded_at": 1_800_000_000_u64 }
            },
            { "criterion": 8, "verdict": "owed", "level": null, "decided_by": null }
        ])
    );
    Ok(())
}

#[test]
fn a_snapshot_whose_states_do_not_follow_from_its_proofs_is_refused() -> TestResult {
    let honest = tramed_api::snapshot::Snapshot::from(&recorded_snapshot()?);

    // A criterion without proof stated as done.
    let mut overstated = honest.clone();
    overstated.criteria[1].verdict = tramed_api::Verdict::Established;
    // A proof stated as played at another commit, or at another date.
    let mut moved = honest.clone();
    if let Some(decided) = moved.criteria[0].decided_by.as_mut() {
        decided.commit = "f".repeat(40);
    }
    let mut younger = honest.clone();
    if let Some(decided) = younger.criteria[0].decided_by.as_mut() {
        decided.recorded_at += 86_400;
    }
    // A state left out.
    let mut silent = honest;
    silent.criteria.pop();

    for wrong in [overstated, moved, younger, silent] {
        assert_eq!(
            tramed_core::snapshot::Snapshot::try_from(wrong),
            Err(InvalidData::Inconsistent(
                "the states of the criteria do not follow from the proofs"
            ))
        );
    }
    Ok(())
}

/// A whole project crosses the network and comes back the same, and what
/// it leaves out when empty is read back as empty.
#[test]
fn an_archive_survives_the_wire() -> TestResult {
    use tramed_core::archive as core;
    use tramed_core::{Archive, Moment};

    let who = |name: &str| core::Who {
        kind: "person".into(),
        name: name.into(),
    };
    let at = Moment::from_unix_seconds(1_700_000_000);
    let archive = Archive {
        signals: vec![core::SignalRow {
            id: 1,
            summary: "Checkout fails".into(),
            source: who("ada"),
            recorded_at: at,
        }],
        intents: vec![core::IntentRow {
            id: 1,
            kind: "fix".into(),
            title: "Fix checkout".into(),
            reason: "It fails".into(),
            proposed_by: who("ada"),
            recorded_at: at,
            criteria: vec![core::CriterionRow {
                id: 1,
                statement: "It works".into(),
                proposed_by: who("grace"),
                recorded_at: at,
            }],
        }],
        decisions: vec![core::DecisionRow {
            id: 1,
            title: "Storage".into(),
            choice: "SQLite".into(),
            reason: "Simple".into(),
            author: who("ada"),
            recorded_at: at,
        }],
        plans: vec![core::PlanRow {
            id: 1,
            intent: 1,
            author: who("ada"),
            recorded_at: at,
            steps: vec![
                core::StepRow {
                    id: 1,
                    position: 0,
                    title: "a".into(),
                    depends_on: Vec::new(),
                },
                core::StepRow {
                    id: 2,
                    position: 1,
                    title: "b".into(),
                    depends_on: vec![1],
                },
            ],
        }],
        runs: vec![core::RunRow {
            id: 1,
            author: who("ada"),
            branch: Some("fix/checkout".into()),
            session: None,
            recorded_at: at,
            assignments: vec![core::AssignmentRow {
                intent: 1,
                step: Some(2),
                recorded_at: at,
            }],
            events: vec![core::RunEventRow {
                kind: "ended".into(),
                reason: Some("done".into()),
                recorded_at: at,
            }],
        }],
        proofs: vec![core::ProofRow {
            id: 1,
            criterion: 1,
            commit: "ab".repeat(20),
            verdict: "established".into(),
            claimed_level: "T1".into(),
            author: who("ada"),
            recorded_at: at,
            evidence: vec![core::EvidenceRow {
                kind: "code_citation".into(),
                detail: "The guard is here".into(),
                location: Some("src/checkout.rs:10".into()),
                added_by: who("ada"),
                recorded_at: at,
            }],
            paths: vec!["src/checkout.rs".into()],
        }],
    };

    let wire = tramed_api::archive::Archive::from(archive.clone());
    let json = serde_json::to_string(&wire)?;
    let back: tramed_api::archive::Archive = serde_json::from_str(&json)?;
    assert_eq!(Archive::from(back), archive);
    // Dates travel as seconds since 1970.
    assert!(json.contains(r#""recorded_at":1700000000"#));

    let empty: tramed_api::archive::Archive = serde_json::from_str("{}")?;
    assert!(Archive::from(empty).is_empty());
    Ok(())
}
