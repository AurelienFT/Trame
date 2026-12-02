//! What every [`Store`] must do, whatever keeps the data.
//!
//! Each case here uses the `Store` trait and nothing else, so the same cases
//! run against the local SQLite store, the server's Postgres store and a
//! store reached over HTTP (decision 0006). A backend that passes keeps the
//! rules; one that does not is not a `Store`, even if it compiles.
//!
//! A backend gives the suite a [`Project`]: one empty project that can be
//! opened several times. Cases open it again after writing, to check that
//! what was written is what another reader finds.
//!
//! Available to other crates with the `store-suite` cargo feature. Run it
//! with [`run`] from a test.

use std::error::Error as StdError;
use std::fmt;

use crate::{
    Actor, Approval, CommitSha, CriterionId, Error, Evidence, Intent, IntentId, IntentKind, Level,
    Moment, PlanId, ProofId, ProofProposal, RepoPath, RunId, StepDraft, StepId, Store, StoreError,
    Verdict,
};

/// One empty project of the backend under test.
pub trait Project {
    /// Opens the project. Every call reaches the same data, like two
    /// processes working on one project.
    fn open(&self) -> Result<Box<dyn Store>, StoreError>;
}

/// What a case returns: nothing, or why the backend fails it.
pub type CaseResult = Result<(), Box<dyn StdError>>;

/// One behaviour every store must have.
pub struct Case {
    /// The behaviour, as a sentence in snake case.
    pub name: &'static str,
    /// Checks it on an empty project.
    pub check: fn(&dyn Project) -> CaseResult,
}

/// The cases a backend failed, and why.
#[derive(Debug)]
pub struct Failures(Vec<(&'static str, String)>);

impl Failures {
    /// The names of the failed cases.
    pub fn names(&self) -> Vec<&'static str> {
        self.0.iter().map(|(name, _)| *name).collect()
    }
}

impl fmt::Display for Failures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} store case(s) failed:", self.0.len())?;
        for (name, why) in &self.0 {
            writeln!(f, "- {name}: {why}")?;
        }
        Ok(())
    }
}

impl StdError for Failures {}

/// Runs every case, each on its own empty project made by `fresh`. Returns
/// how many cases passed, or every case that failed. A project that cannot
/// be made counts as a failure of the case that needed it.
pub fn run<P, E>(mut fresh: impl FnMut() -> Result<P, E>) -> Result<usize, Failures>
where
    P: Project,
    E: fmt::Display,
{
    let mut failures = Vec::new();
    for case in CASES {
        let outcome = match fresh() {
            Ok(project) => (case.check)(&project).map_err(|e| e.to_string()),
            Err(e) => Err(format!("no project to test on: {e}")),
        };
        if let Err(why) = outcome {
            failures.push((case.name, why));
        }
    }
    if failures.is_empty() {
        Ok(CASES.len())
    } else {
        Err(Failures(failures))
    }
}

/// Fails the case, with the place and the condition, when it does not hold.
macro_rules! ensure {
    ($condition:expr) => {
        if !$condition {
            return Err(format!(
                "{}:{}: expected `{}`",
                file!(),
                line!(),
                stringify!($condition)
            )
            .into());
        }
    };
}

/// Fails the case when the two values differ, and shows both.
macro_rules! ensure_eq {
    ($left:expr, $right:expr) => {
        match (&$left, &$right) {
            (left, right) => {
                if left != right {
                    return Err(format!(
                        "{}:{}: `{}` is {:?}, expected {:?}",
                        file!(),
                        line!(),
                        stringify!($left),
                        left,
                        right
                    )
                    .into());
                }
            }
        }
    };
}

macro_rules! cases {
    ($($name:ident),* $(,)?) => {
        /// Every case, in the order they run.
        pub const CASES: &[Case] = &[
            $(Case { name: stringify!($name), check: $name }),*
        ];
    };
}

cases![
    signals_are_kept_in_order_with_their_source,
    decisions_are_kept,
    an_intent_is_kept_with_its_criteria_and_their_authors,
    what_is_written_is_what_another_reader_finds,
    criterion_numbers_are_not_reused_across_intents,
    an_agent_cannot_approve_and_nothing_changes,
    an_approval_is_kept_with_the_person_who_gave_it,
    a_criterion_added_after_approval_makes_the_intent_wait_again,
    an_approval_without_criteria_is_refused,
    a_refused_write_keeps_nothing,
    an_unknown_intent_is_not_found,
    a_plan_is_kept_with_steps_after_their_dependencies,
    an_intent_can_get_several_plans_oldest_first,
    a_dependency_listed_twice_counts_once,
    a_refused_plan_keeps_nothing,
    a_run_by_hand_and_a_run_by_an_agent_are_kept_the_same_way,
    a_run_learns_what_it_works_on_later_and_the_latest_counts,
    a_run_cannot_take_a_step_of_another_intent,
    a_refused_run_keeps_nothing,
    a_run_is_found_by_its_session_ended_and_picked_up_again,
    a_refused_run_event_changes_nothing,
    the_store_grants_the_level_not_the_author,
    the_store_dates_a_proof_and_a_raise_does_not_change_the_date,
    the_files_a_proof_depends_on_are_kept_sorted_once_each,
    every_kind_of_evidence_is_kept,
    someone_else_raises_a_proof_and_the_raise_is_kept,
    an_author_cannot_raise_its_own_proof,
    a_refused_proof_keeps_nothing,
    a_chore_cannot_reach_fix_confirmed,
];

// --- Helpers ---------------------------------------------------------------

fn ada() -> Result<Actor, Error> {
    Actor::person("Ada")
}

fn claude() -> Result<Actor, Error> {
    Actor::agent("claude")
}

fn intent_with_criterion(store: &mut dyn Store) -> Result<Intent, Box<dyn StdError>> {
    let intent = store.propose_intent(
        IntentKind::Feature,
        "List intents",
        "Visibility",
        &claude()?,
    )?;
    Ok(store.propose_criterion(intent.id(), "Lists every intent", &claude()?)?)
}

fn draft(title: &str, depends_on: &[usize]) -> StepDraft {
    StepDraft {
        title: title.into(),
        depends_on: depends_on.to_vec(),
    }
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
) -> Result<ProofProposal, Box<dyn StdError>> {
    let Some(criterion) = intent.criteria().first() else {
        return Err("the intent has no criterion".into());
    };
    Ok(ProofProposal {
        criterion: criterion.id(),
        commit: sha()?,
        verdict: Verdict::Established,
        claimed_level: claimed,
        evidence,
        covers: Vec::new(),
        author: claude()?,
    })
}

/// Fills an empty project with one of everything a store records: signals,
/// two intents (the first approved), a decision, two plans with
/// dependencies, runs that were assigned, ended and resumed, and proofs,
/// one of them raised by someone else. For tests that move a whole project.
pub fn fill(store: &mut dyn Store) -> CaseResult {
    store.file_signal("Checkout fails on Safari", &ada()?)?;
    store.file_signal("A test is flaky", &claude()?)?;

    let first = store.propose_intent(IntentKind::Fix, "Fix checkout", "It fails", &claude()?)?;
    store.propose_criterion(first.id(), "Checkout works on Safari", &claude()?)?;
    let first = store.propose_criterion(first.id(), "A test covers it", &ada()?)?;
    store.approve_intent(first.id(), &ada()?)?;
    let second = store.propose_intent(IntentKind::Feature, "Export", "Asked for", &ada()?)?;
    let second = store.propose_criterion(second.id(), "A file is written", &ada()?)?;

    store.record_decision("Storage", "SQLite", "Concurrent writers", &claude()?)?;

    store.write_plan(first.id(), &claude()?, &[draft("a", &[])])?;
    let plan = store.write_plan(
        first.id(),
        &ada()?,
        &[draft("b", &[]), draft("c", &[0]), draft("d", &[0, 1])],
    )?;

    let run = store.start_run(&claude()?, Some("fix/checkout"), Some("session-1"))?;
    store.assign_run(run.id(), second.id(), None)?;
    store.assign_run(
        run.id(),
        first.id(),
        plan.steps().first().map(|step| step.id()),
    )?;
    store.end_run(run.id(), "the session ended")?;
    store.resume_run(run.id())?;
    store.end_run(run.id(), "done")?;
    store.start_run(&ada()?, None, None)?;

    let proof = store.attach_proof(ProofProposal {
        criterion: first_criterion(&first)?,
        commit: sha()?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test {
            name: "checkout_works_on_safari".into(),
        },
        covers: vec![
            RepoPath::parse("src/checkout.rs")?,
            RepoPath::parse("src/cart.rs")?,
        ],
        author: claude()?,
    })?;
    store.raise_proof(
        proof.id(),
        Evidence::Reproduction {
            report: "Ran it on Safari 18".into(),
        },
        &ada()?,
    )?;
    store.attach_proof(ProofProposal {
        criterion: first_criterion(&second)?,
        commit: sha()?,
        verdict: Verdict::Owed,
        claimed_level: Level::T0,
        evidence: Evidence::Claim {
            note: "Not written yet".into(),
        },
        covers: Vec::new(),
        author: ada()?,
    })?;
    Ok(())
}

fn first_criterion(intent: &Intent) -> Result<CriterionId, Box<dyn StdError>> {
    match intent.criteria().first() {
        Some(criterion) => Ok(criterion.id()),
        None => Err("the intent has no criterion".into()),
    }
}

// --- Signals, decisions, intents ------------------------------------------

fn signals_are_kept_in_order_with_their_source(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let first = store.file_signal("  panic in init ", &Actor::integration("sentry")?)?;
    let second = store.file_signal("idea: export", &ada()?)?;
    ensure_eq!(first.id().get(), 1);
    ensure_eq!(second.id().get(), 2);
    ensure_eq!(first.summary(), "panic in init");
    ensure_eq!(store.signals()?, [first, second]);
    Ok(())
}

fn decisions_are_kept(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let decision = store.record_decision("Storage", "SQLite", "Concurrent writers", &claude()?)?;
    ensure_eq!(store.decisions()?, [decision]);
    Ok(())
}

fn an_intent_is_kept_with_its_criteria_and_their_authors(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let intent = store.propose_criterion(intent.id(), "Shows approval state", &ada()?)?;
    ensure_eq!(intent.criteria().len(), 2);
    ensure_eq!(intent.criteria()[1].proposed_by(), &ada()?);
    ensure_eq!(store.intent(intent.id())?, intent);
    ensure_eq!(store.intents()?, [intent]);
    Ok(())
}

fn what_is_written_is_what_another_reader_finds(project: &dyn Project) -> CaseResult {
    let saved = {
        let mut store = project.open()?;
        store.file_signal("s", &ada()?)?;
        store.record_decision("t", "c", "r", &ada()?)?;
        let intent = intent_with_criterion(store.as_mut())?;
        store.approve_intent(intent.id(), &ada()?)?
    };
    let store = project.open()?;
    ensure_eq!(store.intent(saved.id())?, saved);
    ensure!(store.intent(saved.id())?.is_approved());
    ensure_eq!(store.signals()?.len(), 1);
    ensure_eq!(store.decisions()?.len(), 1);
    Ok(())
}

fn criterion_numbers_are_not_reused_across_intents(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let a = intent_with_criterion(store.as_mut())?;
    let b = intent_with_criterion(store.as_mut())?;
    ensure!(a.id() != b.id());
    ensure!(first_criterion(&a)? != first_criterion(&b)?);
    Ok(())
}

fn an_agent_cannot_approve_and_nothing_changes(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let refused = store.approve_intent(intent.id(), &claude()?);
    ensure!(matches!(
        refused,
        Err(StoreError::Rule(Error::NotAPerson { .. }))
    ));
    ensure!(!store.intent(intent.id())?.is_approved());
    ensure!(!project.open()?.intent(intent.id())?.is_approved());
    Ok(())
}

fn an_approval_is_kept_with_the_person_who_gave_it(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    store.approve_intent(intent.id(), &ada()?)?;
    let loaded = store.intent(intent.id())?;
    ensure_eq!(loaded.approval(), &Approval::Approved { by: ada()? });
    let twice = store.approve_intent(intent.id(), &ada()?);
    ensure!(matches!(
        twice,
        Err(StoreError::Rule(Error::AlreadyApproved))
    ));
    Ok(())
}

fn a_criterion_added_after_approval_makes_the_intent_wait_again(
    project: &dyn Project,
) -> CaseResult {
    let intent = {
        let mut store = project.open()?;
        let intent = intent_with_criterion(store.as_mut())?;
        store.approve_intent(intent.id(), &ada()?)?;
        store.propose_criterion(intent.id(), "One more", &claude()?)?
    };
    ensure_eq!(intent.approval(), &Approval::Pending);

    let mut store = project.open()?;
    let loaded = store.intent(intent.id())?;
    ensure_eq!(loaded.approval(), &Approval::Pending);
    ensure_eq!(loaded.criteria().len(), 2);

    let again = store.approve_intent(intent.id(), &ada()?)?;
    ensure!(again.is_approved());
    ensure!(store.intent(intent.id())?.is_approved());
    Ok(())
}

fn an_approval_without_criteria_is_refused(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = store.propose_intent(IntentKind::Fix, "t", "r", &ada()?)?;
    let refused = store.approve_intent(intent.id(), &ada()?);
    ensure!(matches!(refused, Err(StoreError::Rule(Error::NoCriteria))));
    ensure!(!store.intent(intent.id())?.is_approved());
    Ok(())
}

fn a_refused_write_keeps_nothing(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    ensure!(matches!(
        store.propose_intent(IntentKind::Feature, " ", "r", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("title")))
    ));
    ensure!(matches!(
        store.file_signal("", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("summary")))
    ));
    ensure!(matches!(
        store.record_decision("t", "c", "", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("reason")))
    ));
    ensure!(store.intents()?.is_empty());
    let intent = store.propose_intent(IntentKind::Feature, "t", "r", &ada()?)?;
    ensure!(matches!(
        store.propose_criterion(intent.id(), "  ", &ada()?),
        Err(StoreError::Rule(Error::EmptyField("criterion")))
    ));

    let reader = project.open()?;
    ensure_eq!(reader.intents()?.len(), 1);
    ensure!(reader.signals()?.is_empty());
    ensure!(reader.decisions()?.is_empty());
    ensure!(reader.intent(intent.id())?.criteria().is_empty());
    Ok(())
}

fn an_unknown_intent_is_not_found(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let missing = IntentId::new(9);
    let not_found = |result: Result<Intent, StoreError>| {
        matches!(
            result,
            Err(StoreError::NotFound {
                what: "intent",
                id: 9
            })
        )
    };
    ensure!(not_found(store.intent(missing)));
    ensure!(not_found(store.propose_criterion(missing, "c", &ada()?)));
    ensure!(not_found(store.approve_intent(missing, &ada()?)));
    ensure!(store.intents()?.is_empty());
    Ok(())
}

// --- Plans -----------------------------------------------------------------

fn a_plan_is_kept_with_steps_after_their_dependencies(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[
            draft("ship", &[1, 2]),
            draft("model", &[]),
            draft("store", &[1]),
        ],
    )?;
    let titles: Vec<_> = plan.steps().iter().map(|step| step.title()).collect();
    ensure_eq!(titles, ["model", "store", "ship"]);
    ensure_eq!(plan.intent(), intent.id());
    ensure_eq!(plan.author(), &claude()?);
    ensure_eq!(plan.steps()[2].depends_on().len(), 2);
    drop(store);

    let store = project.open()?;
    ensure_eq!(store.plan(plan.id())?, plan);
    ensure_eq!(store.plans_for(intent.id())?, [plan]);
    Ok(())
}

fn an_intent_can_get_several_plans_oldest_first(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let first = store.write_plan(intent.id(), &claude()?, &[draft("a", &[])])?;
    let second = store.write_plan(intent.id(), &ada()?, &[draft("b", &[]), draft("c", &[0])])?;
    let ids = |plan: &crate::Plan| -> Vec<StepId> { plan.steps().iter().map(|s| s.id()).collect() };
    ensure!(ids(&first).iter().all(|id| !ids(&second).contains(id)));
    ensure_eq!(store.plans_for(intent.id())?, [first, second]);
    Ok(())
}

fn a_dependency_listed_twice_counts_once(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[draft("a", &[]), draft("b", &[0, 0])],
    )?;
    ensure_eq!(plan.steps()[1].depends_on().len(), 1);
    ensure_eq!(store.plan(plan.id())?, plan);
    Ok(())
}

fn a_refused_plan_keeps_nothing(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let who = claude()?;

    let cycle = store.write_plan(intent.id(), &who, &[draft("a", &[1]), draft("b", &[0])]);
    ensure!(matches!(
        cycle,
        Err(StoreError::Rule(Error::DependencyCycle(_)))
    ));

    let out_of_range = store.write_plan(intent.id(), &who, &[draft("a", &[5])]);
    ensure!(matches!(
        out_of_range,
        Err(StoreError::Rule(Error::UnknownStepPosition {
            step: 0,
            dependency: 5
        }))
    ));

    let untitled = store.write_plan(intent.id(), &who, &[draft(" ", &[])]);
    ensure!(matches!(
        untitled,
        Err(StoreError::Rule(Error::EmptyField("step title")))
    ));

    let no_intent = store.write_plan(IntentId::new(99), &who, &[draft("a", &[])]);
    ensure!(matches!(
        no_intent,
        Err(StoreError::NotFound {
            what: "intent",
            id: 99
        })
    ));

    let reader = project.open()?;
    ensure!(reader.plans_for(intent.id())?.is_empty());
    ensure!(matches!(
        reader.plan(PlanId::new(1)),
        Err(StoreError::NotFound {
            what: "plan",
            id: 1
        })
    ));
    Ok(())
}

// --- Runs ------------------------------------------------------------------

fn a_run_by_hand_and_a_run_by_an_agent_are_kept_the_same_way(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let by_hand = store.start_run(&ada()?, Some(" fix/typo "), None)?;
    let by_agent = store.start_run(&claude()?, Some("feat/x"), Some("session-1"))?;
    let bare = store.start_run(&claude()?, None, None)?;
    ensure_eq!(by_hand.author(), &ada()?);
    ensure_eq!(by_hand.branch(), Some("fix/typo"));
    ensure_eq!(by_hand.session(), None);
    ensure_eq!(by_agent.session(), Some("session-1"));
    ensure_eq!(bare.intent(), None);
    drop(store);

    let store = project.open()?;
    ensure_eq!(store.run(by_hand.id())?, by_hand);
    ensure_eq!(store.runs()?, [by_hand, by_agent, bare]);
    Ok(())
}

fn a_run_learns_what_it_works_on_later_and_the_latest_counts(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let plan = store.write_plan(
        intent.id(),
        &claude()?,
        &[draft("a", &[]), draft("b", &[0])],
    )?;
    let run = store.start_run(&claude()?, None, Some("s"))?;

    let assigned = store.assign_run(run.id(), intent.id(), None)?;
    ensure_eq!(assigned.intent(), Some(intent.id()));
    ensure_eq!(assigned.step(), None);

    let step = plan.steps()[1].id();
    let reassigned = store.assign_run(run.id(), intent.id(), Some(step))?;
    ensure_eq!(reassigned.step(), Some(step));
    ensure_eq!(reassigned.session(), Some("s"));
    drop(store);

    ensure_eq!(project.open()?.run(run.id())?, reassigned);
    Ok(())
}

fn a_run_cannot_take_a_step_of_another_intent(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let mine = intent_with_criterion(store.as_mut())?;
    let other = intent_with_criterion(store.as_mut())?;
    let plan = store.write_plan(other.id(), &claude()?, &[draft("a", &[])])?;
    let foreign = plan.steps()[0].id();
    let run = store.start_run(&claude()?, None, None)?;

    let refused = store.assign_run(run.id(), mine.id(), Some(foreign));
    ensure!(matches!(
        refused,
        Err(StoreError::Rule(Error::StepOutsideIntent { step, intent }))
            if step == foreign && intent == mine.id()
    ));
    ensure_eq!(project.open()?.run(run.id())?, run);
    Ok(())
}

fn a_refused_run_keeps_nothing(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    ensure!(matches!(
        store.start_run(&ada()?, Some(" "), None),
        Err(StoreError::Rule(Error::EmptyField("branch")))
    ));
    ensure!(matches!(
        store.start_run(&ada()?, None, Some("")),
        Err(StoreError::Rule(Error::EmptyField("session")))
    ));
    ensure!(store.runs()?.is_empty());

    let run = store.start_run(&ada()?, None, None)?;
    ensure!(matches!(
        store.assign_run(RunId::new(9), intent.id(), None),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    ensure!(matches!(
        store.assign_run(run.id(), IntentId::new(9), None),
        Err(StoreError::NotFound {
            what: "intent",
            id: 9
        })
    ));
    ensure!(matches!(
        store.assign_run(run.id(), intent.id(), Some(StepId::new(9))),
        Err(StoreError::NotFound {
            what: "step",
            id: 9
        })
    ));
    ensure!(matches!(
        store.run(RunId::new(9)),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    ensure_eq!(project.open()?.runs()?, [run]);
    Ok(())
}

fn a_run_is_found_by_its_session_ended_and_picked_up_again(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    ensure_eq!(store.run_for_session("s-1")?, None);
    let run = store.start_run(&claude()?, Some("feat/x"), Some("s-1"))?;
    store.start_run(&claude()?, None, Some("s-2"))?;
    ensure_eq!(store.run_for_session("s-1")?, Some(run.clone()));

    let ended = store.end_run(run.id(), "prompt_input_exit")?;
    ensure_eq!(ended.ended(), Some("prompt_input_exit"));
    ensure!(matches!(
        store.end_run(run.id(), "again"),
        Err(StoreError::Rule(Error::RunAlreadyEnded(_)))
    ));
    drop(store);

    let mut store = project.open()?;
    ensure_eq!(store.run(run.id())?, ended);
    ensure_eq!(store.run_for_session("s-1")?, Some(ended));

    let resumed = store.resume_run(run.id())?;
    ensure_eq!(resumed.ended(), None);
    ensure!(matches!(
        store.resume_run(run.id()),
        Err(StoreError::Rule(Error::RunNotEnded(_)))
    ));
    ensure_eq!(store.run(run.id())?, resumed);
    ensure_eq!(project.open()?.run(run.id())?, resumed);
    Ok(())
}

fn a_refused_run_event_changes_nothing(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let run = store.start_run(&claude()?, None, Some("s"))?;
    ensure!(matches!(
        store.end_run(run.id(), " "),
        Err(StoreError::Rule(Error::EmptyField("reason")))
    ));
    ensure!(matches!(
        store.end_run(RunId::new(9), "x"),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    ensure!(matches!(
        store.resume_run(RunId::new(9)),
        Err(StoreError::NotFound { what: "run", id: 9 })
    ));
    ensure!(matches!(
        store.resume_run(run.id()),
        Err(StoreError::Rule(Error::RunNotEnded(_)))
    ));
    ensure_eq!(project.open()?.run(run.id())?, run);
    Ok(())
}

// --- Proofs ----------------------------------------------------------------

fn the_store_grants_the_level_not_the_author(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let proof = store.attach_proof(proposal(&intent, Level::T4, test_evidence())?)?;
    ensure_eq!(proof.claimed_level(), Level::T4);
    ensure_eq!(proof.level(), Level::T2);
    ensure_eq!(proof.commit(), &sha()?);
    ensure_eq!(proof.author(), &claude()?);
    drop(store);

    let store = project.open()?;
    let loaded = store.proof(proof.id())?;
    ensure_eq!(loaded, proof);
    ensure_eq!(loaded.level(), Level::T2);
    ensure_eq!(store.proofs_for(first_criterion(&intent)?)?, [proof]);
    Ok(())
}

fn the_store_dates_a_proof_and_a_raise_does_not_change_the_date(
    project: &dyn Project,
) -> CaseResult {
    // The store's clock and this machine's are allowed a minute apart.
    const SLACK: u64 = 60;
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let before = Moment::now().unix_seconds();
    let proof = store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;
    let after = Moment::now().unix_seconds();
    let recorded = proof.recorded_at().unix_seconds();
    ensure!(recorded + SLACK >= before && recorded <= after + SLACK);

    let raised = store.raise_proof(proof.id(), reproduction(), &ada()?)?;
    ensure_eq!(raised.recorded_at(), proof.recorded_at());
    ensure_eq!(
        project.open()?.proof(proof.id())?.recorded_at(),
        proof.recorded_at()
    );
    Ok(())
}

fn the_files_a_proof_depends_on_are_kept_sorted_once_each(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let mut with_paths = proposal(&intent, Level::T2, test_evidence())?;
    with_paths.covers = vec![
        RepoPath::parse("crates/core/src/plan.rs")?,
        RepoPath::parse("crates/cli/")?,
        RepoPath::parse("crates/core/src/plan.rs")?,
    ];
    let proof = store.attach_proof(with_paths)?;
    let covers: Vec<_> = proof.covers().iter().map(RepoPath::as_str).collect();
    ensure_eq!(covers, ["crates/cli", "crates/core/src/plan.rs"]);
    drop(store);

    ensure_eq!(project.open()?.proof(proof.id())?, proof);
    Ok(())
}

fn every_kind_of_evidence_is_kept(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let feature = intent_with_criterion(store.as_mut())?;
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
        ensure_eq!(proof.level(), expected);
        let loaded = project.open()?.proof(proof.id())?;
        ensure_eq!(loaded.evidence(), [evidence]);
        ensure_eq!(loaded, proof);
    }
    ensure_eq!(store.proofs_for(first_criterion(&feature)?)?.len(), 3);
    ensure_eq!(store.proofs_for(first_criterion(&fix)?)?.len(), 1);
    Ok(())
}

fn someone_else_raises_a_proof_and_the_raise_is_kept(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let proof = store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;
    let checker = Actor::agent("checker")?;

    let raised = store.raise_proof(proof.id(), reproduction(), &checker)?;
    ensure_eq!(raised.level(), Level::T3);
    ensure_eq!(raised.raised_by(), [checker]);
    ensure_eq!(raised.evidence(), [test_evidence(), reproduction()]);

    let lower = store.raise_proof(proof.id(), test_evidence(), &ada()?);
    ensure!(matches!(
        lower,
        Err(StoreError::Rule(Error::LevelNotRaised { .. }))
    ));
    drop(store);

    let loaded = project.open()?.proof(proof.id())?;
    ensure_eq!(loaded, raised);
    ensure_eq!(loaded.level(), Level::T3);
    Ok(())
}

fn an_author_cannot_raise_its_own_proof(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;
    let proof = store.attach_proof(proposal(&intent, Level::T2, test_evidence())?)?;

    let own = store.raise_proof(proof.id(), reproduction(), &claude()?);
    ensure!(matches!(own, Err(StoreError::Rule(Error::SelfRaise))));
    ensure_eq!(project.open()?.proof(proof.id())?, proof);
    Ok(())
}

fn a_refused_proof_keeps_nothing(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let intent = intent_with_criterion(store.as_mut())?;

    let self_check = store.attach_proof(proposal(&intent, Level::T3, reproduction())?);
    ensure!(matches!(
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
    ensure!(matches!(
        fix_on_feature,
        Err(StoreError::Rule(Error::FixLevelOnFeature))
    ));

    let empty = store.attach_proof(proposal(
        &intent,
        Level::T2,
        Evidence::Test { name: "".into() },
    )?);
    ensure!(matches!(
        empty,
        Err(StoreError::Rule(Error::EmptyField("test name")))
    ));

    let mut unknown = proposal(&intent, Level::T2, test_evidence())?;
    unknown.criterion = CriterionId::new(99);
    ensure!(matches!(
        store.attach_proof(unknown),
        Err(StoreError::NotFound {
            what: "criterion",
            id: 99
        })
    ));
    ensure!(matches!(
        store.proofs_for(CriterionId::new(99)),
        Err(StoreError::NotFound {
            what: "criterion",
            id: 99
        })
    ));
    ensure!(matches!(
        store.raise_proof(ProofId::new(9), reproduction(), &ada()?),
        Err(StoreError::NotFound {
            what: "proof",
            id: 9
        })
    ));
    ensure!(matches!(
        store.proof(ProofId::new(9)),
        Err(StoreError::NotFound {
            what: "proof",
            id: 9
        })
    ));

    ensure!(
        project
            .open()?
            .proofs_for(first_criterion(&intent)?)?
            .is_empty()
    );
    Ok(())
}

fn a_chore_cannot_reach_fix_confirmed(project: &dyn Project) -> CaseResult {
    let mut store = project.open()?;
    let chore = store.propose_intent(
        IntentKind::Chore,
        "Rename helpers",
        "Clearer names",
        &ada()?,
    )?;
    let chore = store.propose_criterion(chore.id(), "No behaviour changes", &ada()?)?;
    drop(store);

    let mut store = project.open()?;
    ensure_eq!(store.intent(chore.id())?.kind(), IntentKind::Chore);
    let fix_level = store.attach_proof(proposal(
        &chore,
        Level::T4,
        Evidence::FixConfirmed {
            failing_test: "t".into(),
        },
    )?);
    ensure!(matches!(
        fix_level,
        Err(StoreError::Rule(Error::FixLevelOnFeature))
    ));
    Ok(())
}
