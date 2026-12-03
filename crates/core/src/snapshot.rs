//! A project as a client shows it at one moment: the snapshot a screen, a
//! command or an agent reads.
//!
//! A [`Snapshot`] holds the domain objects (intents, proofs, runs, decisions,
//! signals) together with the facts that surround them: where an intent came
//! from, the zone its changes fall under, whether it shipped, what a run is
//! doing, what a proof takes for granted, and the proposals waiting in
//! triage. It also holds the derivations every client must agree on, such as
//! what a criterion shows once its zone's policy is applied.
//!
//! Clients get a snapshot through a [`ProjectClient`]. A store records only
//! part of this: [`Snapshot::from_store`] builds a snapshot from what one
//! holds, and every surrounding fact nothing records is absent from it
//! (decision 0007). Absent is not the same as none: a screen must not show
//! "no proposals" when proposals are simply not recorded.
//!
//! Durations are relative to the moment the snapshot was taken.

use std::fmt;

use crate::{
    Actor, ActorKind, CriterionId, CriterionStatus, Decision, Evidence, Intent, IntentId, Level,
    Moment, Plan, Proof, RepoPath, Run, Signal, SignalId, StepId, Store, StoreError, Verdict,
    criterion_status,
};

/// Why a snapshot could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The dataset breaks a rule of the domain.
    Domain(crate::Error),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(error) => write!(f, "the project data is not valid: {error}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<crate::Error> for ClientError {
    fn from(error: crate::Error) -> Self {
        Self::Domain(error)
    }
}

/// Where the screens get a project from.
pub trait ProjectClient {
    /// Everything the screens show, as it stands now.
    fn snapshot(&self) -> Result<Snapshot, ClientError>;
}

/// One project, as it stands at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The project itself.
    pub project: Project,
    /// Intents, in the order they were proposed.
    pub intents: Vec<IntentEntry>,
    /// Every proof, oldest first.
    pub proofs: Vec<Proof>,
    /// Every run, oldest first.
    pub runs: Vec<RunEntry>,
    /// Recorded decisions, oldest first.
    pub decisions: Vec<DecisionEntry>,
    /// What proofs rely on without proving it. `None` when nothing records
    /// assumptions, which is not the same as there being none.
    pub assumptions: Option<Vec<Assumption>>,
    /// Raw signals.
    pub signals: Vec<SignalEntry>,
    /// Signals grouped into proposals that wait for a person. `None` when
    /// nothing groups signals, which is not the same as an empty triage.
    pub proposals: Option<Vec<Proposal>>,
}

impl Snapshot {
    /// A snapshot of what a store records, and nothing else: every fact
    /// nothing records is absent.
    ///
    /// `name` is the project's name, which the store does not hold.
    pub fn from_store(name: &str, store: &dyn Store) -> Result<Self, StoreError> {
        let mut intents = Vec::new();
        let mut proofs = Vec::new();
        for intent in store.intents()? {
            for criterion in intent.criteria() {
                proofs.extend(store.proofs_for(criterion.id())?);
            }
            // The latest plan is the one in force.
            let plan = store.plans_for(intent.id())?.pop();
            intents.push(IntentEntry::recorded(intent, plan));
        }
        proofs.sort_by_key(Proof::id);
        Ok(Self::recorded(
            name,
            intents,
            proofs,
            store.runs()?,
            store.decisions()?,
            store.signals()?,
        ))
    }

    /// A snapshot made of recorded facts only. The surrounding facts are
    /// absent, and what can be derived from the facts given is derived.
    pub fn recorded(
        name: &str,
        intents: Vec<IntentEntry>,
        proofs: Vec<Proof>,
        runs: Vec<Run>,
        decisions: Vec<Decision>,
        signals: Vec<Signal>,
    ) -> Self {
        let agents_connected = runs
            .iter()
            .filter(|run| run.ended().is_none() && run.author().kind() == ActorKind::Agent)
            .count();
        Self {
            project: Project {
                name: name.to_owned(),
                agents_connected,
                play_again_after_days: None,
            },
            intents,
            proofs,
            runs: runs.into_iter().map(RunEntry::recorded).collect(),
            decisions: decisions.into_iter().map(DecisionEntry::recorded).collect(),
            assumptions: None,
            signals: signals.into_iter().map(SignalEntry::recorded).collect(),
            proposals: None,
        }
    }

    /// The proposals waiting in triage. Empty when there are none, and also
    /// when nothing records them: see [`Snapshot::proposals`] to tell.
    pub fn triage(&self) -> &[Proposal] {
        self.proposals.as_deref().unwrap_or_default()
    }

    /// The intent with this identifier.
    pub fn intent(&self, id: IntentId) -> Option<&IntentEntry> {
        self.intents.iter().find(|entry| entry.intent.id() == id)
    }

    /// The derived state of a criterion, from its proofs alone; nobody
    /// sets it. It says which commit the deciding proof was played at.
    pub fn status(&self, criterion: CriterionId) -> CriterionStatus {
        let proofs: Vec<Proof> = self
            .proofs
            .iter()
            .filter(|proof| proof.criterion() == criterion)
            .cloned()
            .collect();
        criterion_status(&proofs)
    }

    /// The criteria whose proof is due to be played again as of `now`,
    /// oldest proof first. Empty when the project asks for no reminder.
    pub fn due(&self, now: Moment) -> Vec<Due> {
        let Some(after_days) = self.project.play_again_after_days else {
            return Vec::new();
        };
        let mut due = Vec::new();
        for entry in &self.intents {
            for criterion in entry.intent.criteria() {
                let proofs: Vec<Proof> = self
                    .proofs
                    .iter()
                    .filter(|proof| proof.criterion() == criterion.id())
                    .cloned()
                    .collect();
                let status = criterion_status(&proofs);
                if !status.is_due(now, after_days) {
                    continue;
                }
                let tests = crate::replay::deciding(&proofs)
                    .map(|proof| {
                        let mut names: Vec<String> = Vec::new();
                        for name in proof.evidence().iter().flat_map(Evidence::test_names) {
                            if !names.iter().any(|known| known == name) {
                                names.push(name.to_owned());
                            }
                        }
                        names
                    })
                    .unwrap_or_default();
                due.push(Due {
                    intent: entry.intent.id(),
                    criterion: criterion.id(),
                    status,
                    tests,
                });
            }
        }
        due.sort_by_key(|due| due.status.recorded_at());
        due
    }

    /// The signal with this identifier.
    pub fn signal(&self, id: SignalId) -> Option<&SignalEntry> {
        self.signals.iter().find(|entry| entry.signal.id() == id)
    }
}

/// The project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its name.
    pub name: String,
    /// How many agents are at work on it. From a store, this counts the
    /// agents' runs that have not ended; it is not a count of live
    /// connections, and a session that never said it ended still counts.
    pub agents_connected: usize,
    /// After how many days a proof behind a "Done" is due to be played
    /// again. `None` when the project asks for no such reminder, and from
    /// a store alone, which does not hold the project's settings.
    pub play_again_after_days: Option<u32>,
}

/// A criterion whose "Done" rests on a proof that is due to be played
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The intent it belongs to.
    pub intent: IntentId,
    /// The criterion.
    pub criterion: CriterionId,
    /// Its state, with the commit and the date of the old proof.
    pub status: CriterionStatus,
    /// The tests the proof names. Empty when it names none: then CI cannot
    /// play it, and a person or their agent has to.
    pub tests: Vec<String>,
}

/// An intent and what surrounds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentEntry {
    /// The intent, with its criteria and approval.
    pub intent: Intent,
    /// Where it came from. `None` when nothing records it.
    pub origin: Option<Origin>,
    /// Its plan, once someone wrote one.
    pub plan: Option<Plan>,
    /// The strictest policy of the zones its changes touch (decision 0002).
    pub zone: Option<Zone>,
    /// Set once the code is live.
    pub delivery: Option<Delivery>,
}

impl IntentEntry {
    /// An intent with its plan, as a store records them: where it came
    /// from, its zone and its delivery are not recorded.
    pub fn recorded(intent: Intent, plan: Option<Plan>) -> Self {
        Self {
            intent,
            origin: None,
            plan,
            zone: None,
            delivery: None,
        }
    }
}

/// Where an intent came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Accepted from a triage proposal that merged this many signals.
    Signals(usize),
    /// Opened from an error seen in production.
    ProductionError,
    /// Written directly by whoever proposed it.
    Written,
    /// Proposed by its author while working on something else.
    DuringRun,
}

/// The policy that applies to an intent's changes (decision 0002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// The zone's path, as the project names it.
    pub path: RepoPath,
    /// The lowest level at which a criterion can show as done.
    pub min_level: Level,
    /// Whether a person must take part.
    pub person_check: bool,
}

/// Where and when the code went live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    /// Minutes since it shipped.
    pub minutes_ago: u32,
}

/// A run and what is known about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEntry {
    /// The run: author, intent, step, branch.
    pub run: Run,
    /// What the run is about, for a run that is not tied to a plan step.
    pub title: Option<String>,
    /// Where the run stands.
    pub state: RunState,
    /// Minutes spent, once it started.
    pub minutes: Option<u32>,
    /// Cost so far in cents, when the tool reports one.
    pub cost_cents: Option<u32>,
    /// The criterion its work is meant to back.
    pub serves: Option<CriterionId>,
    /// The signal it was started from, if any.
    pub from_signal: Option<SignalId>,
    /// What it is doing right now, in its own words.
    pub now: Option<String>,
    /// What it did so far, oldest first. `None` when nothing records what
    /// a run does, which is not the same as a run that did nothing.
    pub activity: Option<Vec<Activity>>,
}

/// One thing a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// The time of day, as the session reported it.
    pub at: String,
    /// What happened. Backticks mark code.
    pub text: String,
}

impl RunEntry {
    /// A run as a store records it: running until it says it ended. Its
    /// duration, cost and activity are not recorded.
    pub fn recorded(run: Run) -> Self {
        let state = match run.ended() {
            Some(_) => RunState::Finished,
            None => RunState::Running,
        };
        Self {
            run,
            title: None,
            state,
            minutes: None,
            cost_cents: None,
            serves: None,
            from_signal: None,
            now: None,
            activity: None,
        }
    }

    /// Whether the run is in progress, paused included.
    pub fn is_live(&self) -> bool {
        matches!(self.state, RunState::Running | RunState::Paused { .. })
    }
}

/// Where a run stands. Derived from the session, never set by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    /// Working.
    Running,
    /// Waiting for a person to answer a question.
    Paused {
        /// What it asks.
        question: String,
        /// The answers it offers, if it offers any.
        options: Vec<String>,
    },
    /// Waiting for another step to finish.
    Queued {
        /// The step it waits for.
        behind: StepId,
        /// The file both steps touch, when that is why it waits.
        over: Option<RepoPath>,
    },
    /// Ended normally.
    Finished,
    /// Ended with failing tests.
    Stopped {
        /// How many tests fail.
        failing_tests: u32,
    },
}

/// A decision and where it was taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionEntry {
    /// The decision.
    pub decision: Decision,
    /// The intent it was recorded in, if any.
    pub intent: Option<IntentId>,
    /// Whether it is part of the memory given to every new run.
    pub in_memory: bool,
}

impl DecisionEntry {
    /// A decision as a store records it. Every recorded decision is part
    /// of the memory an agent reads; the intent it was taken in is not
    /// recorded.
    pub fn recorded(decision: Decision) -> Self {
        Self {
            decision,
            intent: None,
            in_memory: true,
        }
    }
}

/// Something a criterion's proof takes for granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assumption {
    /// The criterion whose proof relies on it.
    pub criterion: CriterionId,
    /// What is assumed.
    pub statement: String,
    /// Who declared it.
    pub declared_by: Actor,
}

/// A raw signal and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalEntry {
    /// The signal.
    pub signal: Signal,
    /// The family of its source. `None` when it cannot be told.
    pub channel: Option<Channel>,
    /// A short fact that came with it, such as an event count.
    pub detail: Option<String>,
}

impl SignalEntry {
    /// A signal as a store records it. An agent's or a person's signal has
    /// an obvious family; an integration's does not, since nothing says
    /// whether it watches production or audits the code.
    pub fn recorded(signal: Signal) -> Self {
        let channel = match signal.source().kind() {
            ActorKind::Agent => Some(Channel::Agents),
            ActorKind::Person => Some(Channel::People),
            ActorKind::Integration => None,
        };
        Self {
            signal,
            channel,
            detail: None,
        }
    }
}

/// The family a signal's source belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// An agent noticed it while working.
    Agents,
    /// It was seen in production.
    Production,
    /// A person reported it.
    People,
    /// An audit found it.
    Audit,
}

/// What a proposal would become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalKind {
    /// A bug fix.
    Fix,
    /// A new capability.
    Feature,
    /// Upkeep with no change in behaviour.
    Chore,
    /// A finding from an audit.
    AuditFinding,
}

/// Signals grouped into something a person can accept as an intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// What it would become.
    pub kind: ProposalKind,
    /// Short title.
    pub title: String,
    /// What is wrong or wanted, in a few sentences.
    pub summary: String,
    /// The signals merged into it.
    pub signals: Vec<SignalId>,
    /// Draft criteria, written by whoever grouped the signals.
    pub criteria: Vec<String>,
    /// The policy its changes would fall under (decision 0002).
    pub zone: Option<Zone>,
    /// How many times the same proposal was dismissed before.
    pub dismissed_before: u32,
}

/// What a criterion shows once its zone's policy is taken into account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// The verdict to show.
    pub verdict: Verdict,
    /// The level a proof reached, when one still counts.
    pub level: Option<Level>,
    /// The level the zone asks for and the proof has not reached.
    pub needs: Option<Level>,
}

/// Applies the zone's lowest level (decision 0002): a criterion whose proof
/// is below it is not done yet, and what is missing is that level.
pub fn shown(verdict: Verdict, level: Option<Level>, zone: Option<&Zone>) -> Shown {
    let needs = zone
        .map(|zone| zone.min_level)
        .filter(|min| level.is_none_or(|level| level < *min));
    let verdict = match (verdict, needs) {
        (Verdict::Established, Some(_)) => Verdict::Owed,
        (verdict, _) => verdict,
    };
    Shown {
        verdict,
        level,
        needs,
    }
}

/// How an intent's criteria stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    /// How many criteria the intent has.
    pub total: usize,
    /// How many are done.
    pub done: usize,
    /// How many have a gap.
    pub gaps: usize,
    /// How many have a confirmed failing case.
    pub broken: usize,
}

impl Tally {
    /// Whether every criterion is done. An intent without criteria is not.
    pub fn all_done(self) -> bool {
        self.total > 0 && self.done == self.total
    }

    /// "2 of 4 done".
    pub fn progress(self) -> String {
        format!("{} of {} done", self.done, self.total)
    }
}

/// Counts an intent's criteria by what they show.
pub fn tally(snapshot: &Snapshot, entry: &IntentEntry) -> Tally {
    let mut tally = Tally::default();
    for criterion in entry.intent.criteria() {
        let status = snapshot.status(criterion.id());
        tally.total += 1;
        match shown(status.verdict(), status.level(), entry.zone.as_ref()).verdict {
            Verdict::Established => tally.done += 1,
            Verdict::Invalid => tally.gaps += 1,
            Verdict::Broken => tally.broken += 1,
            Verdict::Owed => {}
        }
    }
    tally
}

/// Whether the intent waits for a person to validate it: approved, every
/// criterion done, not shipped yet.
pub fn ready_to_validate(snapshot: &Snapshot, entry: &IntentEntry) -> bool {
    entry.intent.is_approved() && entry.delivery.is_none() && tally(snapshot, entry).all_done()
}

/// Where a run's step sits in its plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPosition {
    /// The step's title.
    pub title: String,
    /// Its position, starting at 1.
    pub number: usize,
    /// How many steps the plan has.
    pub of: usize,
}

/// Finds the step a run attempts in its intent's plan.
pub fn step_position(snapshot: &Snapshot, entry: &RunEntry) -> Option<StepPosition> {
    let plan = snapshot.intent(entry.run.intent()?)?.plan.as_ref()?;
    let step = entry.run.step()?;
    let index = plan.steps().iter().position(|s| s.id() == step)?;
    Some(StepPosition {
        title: plan.steps().get(index)?.title().to_owned(),
        number: index + 1,
        of: plan.steps().len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CommitSha, Error, Evidence, IntentKind, Moment, PlanId, ProofId, ProofProposal, RunId, Step,
    };

    fn sha(c: char) -> Result<CommitSha, Error> {
        CommitSha::parse(&c.to_string().repeat(40))
    }

    fn zone(min_level: Level) -> Result<Zone, Error> {
        Ok(Zone {
            path: RepoPath::parse("checkout/")?,
            min_level,
            person_check: true,
        })
    }

    fn proof(id: u64, criterion: CriterionId, at: char, level: Level) -> Result<Proof, Error> {
        let evidence = match level {
            Level::T0 => Evidence::Claim {
                note: "done".into(),
            },
            Level::T1 => Evidence::CodeCitation {
                location: "src/a.rs:1".into(),
                explanation: "see".into(),
            },
            _ => Evidence::Test { name: "t".into() },
        };
        Proof::accept(
            ProofId::new(id),
            ProofProposal {
                criterion,
                commit: sha(at)?,
                verdict: Verdict::Established,
                claimed_level: level,
                evidence,
                covers: Vec::new(),
                author: Actor::agent("claude")?,
            },
            IntentKind::Feature,
            Moment::from_unix_seconds(1_800_000_000),
        )
    }

    /// One approved intent with two criteria and a two-step plan, at commit
    /// `a`. Criterion 1 is tested, criterion 2 is only explained. One run
    /// attempts the second step, another is tied to nothing.
    fn snapshot() -> Result<Snapshot, Error> {
        let ada = Actor::person("Ada")?;
        let claude = Actor::agent("claude")?;
        let mut intent = Intent::propose(
            IntentId::new(1),
            IntentKind::Feature,
            "Guest checkout",
            "Fewer abandoned carts",
            ada.clone(),
        )?;
        intent.propose_criterion(CriterionId::new(1), "Guests can pay", claude.clone())?;
        intent.propose_criterion(CriterionId::new(2), "Guests get a receipt", claude.clone())?;
        intent.approve(&ada)?;
        let plan = Plan::new(
            PlanId::new(1),
            intent.id(),
            claude.clone(),
            vec![
                Step::new(StepId::new(1), "Payment form", [])?,
                Step::new(StepId::new(2), "Receipt email", [StepId::new(1)])?,
            ],
        )?;
        let run = |id: u64, step: Option<u64>| -> Result<RunEntry, Error> {
            let mut run = Run::start(RunId::new(id), Actor::agent("claude")?);
            if let Some(step) = step {
                run = run.for_work(IntentId::new(1), Some(StepId::new(step)));
            }
            Ok(RunEntry {
                run,
                title: None,
                state: RunState::Running,
                minutes: Some(3),
                cost_cents: None,
                serves: None,
                from_signal: None,
                now: None,
                activity: Some(Vec::new()),
            })
        };
        Ok(Snapshot {
            project: Project {
                name: "storefront".into(),
                agents_connected: 1,
                play_again_after_days: None,
            },
            intents: vec![IntentEntry {
                intent,
                origin: Some(Origin::Written),
                plan: Some(plan),
                zone: None,
                delivery: None,
            }],
            proofs: vec![
                proof(1, CriterionId::new(1), 'a', Level::T2)?,
                proof(2, CriterionId::new(2), 'a', Level::T1)?,
            ],
            runs: vec![run(1, Some(2))?, run(2, None)?],
            decisions: Vec::new(),
            assumptions: Some(Vec::new()),
            signals: Vec::new(),
            proposals: Some(Vec::new()),
        })
    }

    #[test]
    fn a_proof_below_the_zone_level_is_not_done() -> Result<(), Error> {
        let tested = zone(Level::T2)?;
        let explained = shown(Verdict::Established, Some(Level::T1), Some(&tested));
        assert_eq!(explained.verdict, Verdict::Owed);
        assert_eq!(explained.needs, Some(Level::T2));

        let reached = shown(Verdict::Established, Some(Level::T3), Some(&tested));
        assert_eq!(reached.verdict, Verdict::Established);
        assert_eq!(reached.needs, None);

        let no_zone = shown(Verdict::Established, Some(Level::T0), None);
        assert_eq!(no_zone.verdict, Verdict::Established);
        assert_eq!(no_zone.needs, None);
        Ok(())
    }

    #[test]
    fn a_zone_never_hides_a_finding() -> Result<(), Error> {
        let tested = zone(Level::T2)?;
        for verdict in [Verdict::Invalid, Verdict::Broken] {
            let s = shown(verdict, Some(Level::T1), Some(&tested));
            assert_eq!(s.verdict, verdict);
            assert_eq!(s.needs, Some(Level::T2));
        }
        Ok(())
    }

    #[test]
    fn a_criterion_without_proof_in_a_zone_needs_the_zone_level() -> Result<(), Error> {
        let s = shown(Verdict::Owed, None, Some(&zone(Level::T3)?));
        assert_eq!(s.verdict, Verdict::Owed);
        assert_eq!(s.level, None);
        assert_eq!(s.needs, Some(Level::T3));
        Ok(())
    }

    #[test]
    fn status_is_derived_from_the_proofs_and_says_their_commit() -> Result<(), Error> {
        let snapshot = snapshot()?;
        let tested = snapshot.status(CriterionId::new(1));
        assert_eq!(tested.verdict(), Verdict::Established);
        assert_eq!(tested.level(), Some(Level::T2));
        assert_eq!(
            snapshot.status(CriterionId::new(9)).verdict(),
            Verdict::Owed
        );
        assert_eq!(tested.played_at(), Some(&sha('a')?));
        Ok(())
    }

    #[test]
    fn the_tally_counts_what_criteria_show_under_the_zone() -> Result<(), Error> {
        let mut snapshot = snapshot()?;
        let free = tally(&snapshot, &snapshot.intents[0]);
        assert_eq!(
            (free.total, free.done, free.gaps, free.broken),
            (2, 2, 0, 0)
        );
        assert!(free.all_done());
        assert_eq!(free.progress(), "2 of 2 done");

        snapshot.intents[0].zone = Some(zone(Level::T2)?);
        let strict = tally(&snapshot, &snapshot.intents[0]);
        assert_eq!((strict.total, strict.done), (2, 1));
        assert!(!strict.all_done());
        assert!(!Tally::default().all_done(), "no criteria is not done");
        Ok(())
    }

    #[test]
    fn ready_to_validate_needs_approval_every_criterion_done_and_no_delivery() -> Result<(), Error>
    {
        let mut snapshot = snapshot()?;
        assert!(ready_to_validate(&snapshot, &snapshot.intents[0]));

        snapshot.intents[0].delivery = Some(Delivery { minutes_ago: 5 });
        assert!(
            !ready_to_validate(&snapshot, &snapshot.intents[0]),
            "already shipped"
        );
        snapshot.intents[0].delivery = None;

        snapshot.intents[0].zone = Some(zone(Level::T2)?);
        assert!(
            !ready_to_validate(&snapshot, &snapshot.intents[0]),
            "one criterion below the zone"
        );
        snapshot.intents[0].zone = None;

        let ada = Actor::person("Ada")?;
        snapshot.intents[0]
            .intent
            .propose_criterion(CriterionId::new(3), "One more", ada)?;
        assert!(
            !ready_to_validate(&snapshot, &snapshot.intents[0]),
            "pending approval again"
        );
        Ok(())
    }

    #[test]
    fn a_run_is_placed_in_its_plan_or_nowhere() -> Result<(), Error> {
        let snapshot = snapshot()?;
        assert_eq!(
            step_position(&snapshot, &snapshot.runs[0]),
            Some(StepPosition {
                title: "Receipt email".into(),
                number: 2,
                of: 2
            })
        );
        assert_eq!(step_position(&snapshot, &snapshot.runs[1]), None);
        Ok(())
    }

    #[test]
    fn running_and_paused_runs_are_live() -> Result<(), Error> {
        let mut entry = snapshot()?.runs.remove(0);
        assert!(entry.is_live());
        entry.state = RunState::Paused {
            question: "Expire links after 24 hours or 7 days?".into(),
            options: vec!["24 hours".into(), "7 days".into()],
        };
        assert!(entry.is_live());
        for ended in [
            RunState::Finished,
            RunState::Stopped { failing_tests: 2 },
            RunState::Queued {
                behind: StepId::new(1),
                over: None,
            },
        ] {
            entry.state = ended;
            assert!(!entry.is_live());
        }
        Ok(())
    }

    #[test]
    fn entries_are_found_by_identifier() -> Result<(), Error> {
        let snapshot = snapshot()?;
        assert!(snapshot.intent(IntentId::new(1)).is_some());
        assert!(snapshot.intent(IntentId::new(2)).is_none());
        assert!(snapshot.signal(SignalId::new(1)).is_none());
        Ok(())
    }

    #[cfg(feature = "sqlite")]
    mod from_a_store {
        use super::*;
        use crate::{SqliteStore, StepDraft, StoreError};

        #[test]
        fn the_proofs_due_to_be_played_again_are_listed_oldest_first() -> Result<(), StoreError> {
            let mut store = SqliteStore::open_in_memory()?;
            let (ada, claude) = (Actor::person("Ada")?, Actor::agent("claude")?);
            let intent = store.propose_intent(IntentKind::Feature, "Checkout", "Why", &ada)?;
            for statement in ["Tested", "Explained", "Broken", "Nothing yet"] {
                store.propose_criterion(intent.id(), statement, &ada)?;
            }
            let mut attach = |criterion: u64, verdict, evidence: Evidence| {
                store.attach_proof(ProofProposal {
                    criterion: CriterionId::new(criterion),
                    commit: sha('a')?,
                    verdict,
                    claimed_level: evidence.supports(),
                    evidence,
                    covers: Vec::new(),
                    author: claude.clone(),
                })
            };
            let tested = attach(
                1,
                Verdict::Established,
                Evidence::Test {
                    name: "cart::total, cart::empty".into(),
                },
            )?;
            attach(
                2,
                Verdict::Established,
                Evidence::CodeCitation {
                    location: "src/a.rs:1".into(),
                    explanation: "see".into(),
                },
            )?;
            attach(3, Verdict::Broken, Evidence::Test { name: "t".into() })?;

            let mut snapshot = Snapshot::from_store("shop", &store)?;
            let played = tested.recorded_at().unix_seconds();
            let later = |days: u64| Moment::from_unix_seconds(played + days * 86_400);
            // A store alone holds no setting: nothing is due.
            assert_eq!(snapshot.project.play_again_after_days, None);
            assert!(snapshot.due(later(400)).is_empty());

            snapshot.project.play_again_after_days = Some(30);
            assert!(snapshot.due(later(10)).is_empty());
            let due = snapshot.due(later(40));
            // The two that are "Done"; not the broken one, not the one
            // without a proof.
            let criteria: Vec<u64> = due.iter().map(|due| due.criterion.get()).collect();
            assert_eq!(criteria, [1, 2]);
            assert_eq!(due[0].intent, intent.id());
            assert_eq!(due[0].status.recorded_at(), Some(tested.recorded_at()));
            // CI can play the first, by these tests; nothing can play the
            // second but a person or their agent.
            assert_eq!(due[0].tests, ["cart::total", "cart::empty"]);
            assert!(due[1].tests.is_empty());
            Ok(())
        }

        fn step(title: &str) -> StepDraft {
            StepDraft {
                title: title.into(),
                depends_on: Vec::new(),
            }
        }

        #[test]
        fn a_snapshot_holds_what_the_store_records_and_marks_the_rest_absent()
        -> Result<(), StoreError> {
            let mut store = SqliteStore::open_in_memory()?;
            let (ada, claude, ci) = (
                Actor::person("Ada")?,
                Actor::agent("claude")?,
                Actor::integration("ci")?,
            );
            let intent =
                store.propose_intent(IntentKind::Feature, "Guest checkout", "Why", &ada)?;
            let intent = store.propose_criterion(intent.id(), "No account row", &ada)?;
            store.approve_intent(intent.id(), &ada)?;
            store.write_plan(intent.id(), &claude, &[step("first draft")])?;
            let plan = store.write_plan(intent.id(), &claude, &[step("a"), step("b")])?;
            let criterion = intent.criteria()[0].id();
            let proof = store.attach_proof(ProofProposal {
                criterion,
                commit: sha('a')?,
                verdict: Verdict::Established,
                claimed_level: Level::T2,
                evidence: Evidence::Test { name: "t".into() },
                covers: Vec::new(),
                author: claude.clone(),
            })?;
            let open = store.start_run(&claude, Some("feat/guest"), Some("s1"))?;
            let ended = store.start_run(&claude, None, Some("s2"))?;
            store.end_run(ended.id(), "done")?;
            store.start_run(&ada, None, None)?;
            store.record_decision("Storage", "Postgres", "Shared", &claude)?;
            store.file_signal("Slow page", &claude)?;
            store.file_signal("Typo", &ada)?;
            store.file_signal("Alert", &ci)?;

            let snapshot = Snapshot::from_store("storefront", &store)?;

            // What is recorded is there.
            assert_eq!(snapshot.project.name, "storefront");
            assert_eq!(snapshot.intents.len(), 1);
            assert!(snapshot.intents[0].intent.is_approved());
            assert_eq!(snapshot.intents[0].plan.as_ref(), Some(&plan));
            assert_eq!(snapshot.proofs, std::slice::from_ref(&proof));
            assert_eq!(snapshot.runs.len(), 3);
            assert_eq!(snapshot.runs[0].run.id(), open.id());
            assert_eq!(snapshot.runs[0].state, RunState::Running);
            assert_eq!(snapshot.runs[1].state, RunState::Finished);
            assert_eq!(snapshot.decisions.len(), 1);
            assert!(snapshot.decisions[0].in_memory);
            let channels: Vec<_> = snapshot.signals.iter().map(|s| s.channel).collect();
            assert_eq!(
                channels,
                [Some(Channel::Agents), Some(Channel::People), None]
            );

            // The state of a criterion is the one any client derives.
            let status = snapshot.status(criterion);
            assert_eq!(status.verdict(), Verdict::Established);
            assert_eq!(status.played_at(), Some(proof.commit()));
            assert_eq!(status.recorded_at(), Some(proof.recorded_at()));

            // An agent's run that has not ended counts; a person's does not.
            assert_eq!(snapshot.project.agents_connected, 1);

            // What nothing records is absent, not empty or made up.
            let entry = &snapshot.intents[0];
            assert_eq!(
                (entry.origin, &entry.zone, entry.delivery),
                (None, &None, None)
            );
            assert_eq!(snapshot.assumptions, None);
            assert_eq!(snapshot.proposals, None);
            assert!(snapshot.triage().is_empty());
            for run in &snapshot.runs {
                assert_eq!(run.activity, None);
                assert_eq!((run.minutes, run.cost_cents, &run.now), (None, None, &None));
            }
            Ok(())
        }

        #[test]
        fn an_empty_project_has_an_empty_snapshot() -> Result<(), StoreError> {
            let store = SqliteStore::open_in_memory()?;
            let snapshot = Snapshot::from_store("new", &store)?;
            assert!(snapshot.intents.is_empty() && snapshot.proofs.is_empty());
            assert!(snapshot.runs.is_empty() && snapshot.signals.is_empty());
            assert_eq!(snapshot.project.agents_connected, 0);
            Ok(())
        }
    }
}
