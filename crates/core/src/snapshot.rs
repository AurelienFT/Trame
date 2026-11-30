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
//! Clients get a snapshot through a [`ProjectClient`]. Nothing here is
//! stored yet: the local store does not record these surrounding facts, and
//! the server that will compute a snapshot does not exist. The types are
//! here so that the app, the CLI and the server share one definition.
//!
//! Durations are relative to the moment the snapshot was taken.

use std::fmt;

use crate::{
    Actor, Changes, CommitSha, CriterionId, CriterionStatus, Decision, History, Intent, IntentId,
    Level, Plan, Proof, RepoPath, Run, Signal, SignalId, StepId, Verdict, criterion_status,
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

/// One project, as it stands at one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The project itself.
    pub project: Project,
    /// The commit the criteria are judged at.
    pub head: CommitSha,
    /// Intents, in the order they were proposed.
    pub intents: Vec<IntentEntry>,
    /// Every proof, oldest first.
    pub proofs: Vec<Proof>,
    /// Every run, oldest first.
    pub runs: Vec<RunEntry>,
    /// Recorded decisions, oldest first.
    pub decisions: Vec<DecisionEntry>,
    /// What proofs rely on without proving it.
    pub assumptions: Vec<Assumption>,
    /// Raw signals.
    pub signals: Vec<SignalEntry>,
    /// Signals grouped into proposals that wait for a person.
    pub proposals: Vec<Proposal>,
}

impl Snapshot {
    /// The intent with this identifier.
    pub fn intent(&self, id: IntentId) -> Option<&IntentEntry> {
        self.intents.iter().find(|entry| entry.intent.id() == id)
    }

    /// The derived state of a criterion at [`Snapshot::head`]. Derived by
    /// from the proofs; nobody sets it.
    pub fn status(&self, criterion: CriterionId) -> CriterionStatus {
        let proofs: Vec<Proof> = self
            .proofs
            .iter()
            .filter(|proof| proof.criterion() == criterion)
            .cloned()
            .collect();
        criterion_status(&proofs, &self.head, &SameCommit)
    }

    /// The signal with this identifier.
    pub fn signal(&self, id: SignalId) -> Option<&SignalEntry> {
        self.signals.iter().find(|entry| entry.signal.id() == id)
    }
}

/// History for a snapshot whose proofs were all read at its head: only a
/// proof tied to another commit cannot be placed.
struct SameCommit;

impl History for SameCommit {
    fn changes(&self, from: &CommitSha, to: &CommitSha) -> Changes {
        if from == to {
            Changes::None
        } else {
            Changes::Unknown
        }
    }
}

/// The project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its name.
    pub name: String,
    /// How many agents have a session connected to it.
    pub agents_connected: usize,
}

/// An intent and what surrounds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentEntry {
    /// The intent, with its criteria and approval.
    pub intent: Intent,
    /// Where it came from.
    pub origin: Origin,
    /// Its plan, once someone wrote one.
    pub plan: Option<Plan>,
    /// The strictest policy of the zones its changes touch (decision 0002).
    pub zone: Option<Zone>,
    /// Set once the code is live.
    pub delivery: Option<Delivery>,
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
    /// What it did so far, oldest first.
    pub activity: Vec<Activity>,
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
    /// The family of its source.
    pub channel: Channel,
    /// A short fact that came with it, such as an event count.
    pub detail: Option<String>,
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
    use crate::{Error, Evidence, IntentKind, PlanId, ProofId, ProofProposal, RunId, Step};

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
                activity: Vec::new(),
            })
        };
        Ok(Snapshot {
            project: Project {
                name: "storefront".into(),
                agents_connected: 1,
            },
            head: sha('a')?,
            intents: vec![IntentEntry {
                intent,
                origin: Origin::Written,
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
            assumptions: Vec::new(),
            signals: Vec::new(),
            proposals: Vec::new(),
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
    fn status_is_derived_from_the_proofs_at_the_snapshot_commit() -> Result<(), Error> {
        let mut snapshot = snapshot()?;
        let tested = snapshot.status(CriterionId::new(1));
        assert_eq!(tested.verdict(), Verdict::Established);
        assert_eq!(tested.level(), Some(Level::T2));
        assert_eq!(
            snapshot.status(CriterionId::new(9)).verdict(),
            Verdict::Owed
        );

        // A proof tied to another commit cannot be placed: never done.
        snapshot.head = sha('b')?;
        assert_eq!(
            snapshot.status(CriterionId::new(1)).verdict(),
            Verdict::Owed
        );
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
}
