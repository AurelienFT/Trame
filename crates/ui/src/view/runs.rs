//! What the Runs screen shows: open runs grouped by intent, and one run in
//! detail.

use tramed_core::{IntentId, RunId, Verdict};

use super::intent::{failing, zone_rule};
use super::{Tone, duration, run_title, step_position};
use crate::data::{Activity, RunEntry, RunState, Snapshot};

/// The whole screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunsView {
    /// "2 running, 1 paused, 1 queued."
    pub summary: String,
    /// Runs kept apart because they touch the same file.
    pub collisions: Vec<Collision>,
    /// Runs, grouped by the intent they serve.
    pub groups: Vec<Group>,
}

/// Two runs that would have touched the same file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collision {
    /// What happened. Backticks mark code.
    pub text: String,
    /// The prompt to start the waiting run anyway, in one's own session.
    pub prompt: String,
}

/// The runs of one intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The intent's title, or what the runs have in common.
    pub title: String,
    /// A remark on the group, such as a race.
    pub note: Option<String>,
    /// Its runs.
    pub rows: Vec<Row>,
}

/// What kind of state a run is in. Each has its own marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    /// Working.
    Running,
    /// Waiting for an answer.
    Paused,
    /// Waiting for another step.
    Queued,
    /// Ended normally.
    Done,
    /// Ended with failing tests.
    Stopped,
}

impl StateKind {
    /// The CSS class of the state's marker and colour.
    pub fn class(self) -> &'static str {
        match self {
            Self::Running => "s-running",
            Self::Paused => "s-paused",
            Self::Queued => "s-queued",
            Self::Done => "s-done",
            Self::Stopped => "s-stopped",
        }
    }
}

/// One run in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The run.
    pub id: RunId,
    /// The step it attempts, or its own title.
    pub step: String,
    /// Who runs it: an agent or a person.
    pub author: String,
    /// Its branch.
    pub branch: String,
    /// Time spent, when it is known.
    pub time: Option<String>,
    /// Why no time is shown: the run waits for its turn, or nothing records
    /// how long a run takes. The two are not the same.
    pub no_time: &'static str,
    /// Cost so far, when the tool reports one.
    pub cost: Option<String>,
    /// Its state in words.
    pub state: String,
    /// Its state's kind.
    pub kind: StateKind,
}

fn kind(state: &RunState) -> StateKind {
    match state {
        RunState::Running => StateKind::Running,
        RunState::Paused { .. } => StateKind::Paused,
        RunState::Queued { .. } => StateKind::Queued,
        RunState::Finished => StateKind::Done,
        RunState::Stopped { .. } => StateKind::Stopped,
    }
}

/// "$0.84".
pub fn cost(cents: u32) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// Whether a step is still open: one of its runs has not ended normally.
/// Runs outside a plan are open while they are not finished.
fn is_open(snapshot: &Snapshot, run: &RunEntry) -> bool {
    match run.run.step() {
        Some(step) => snapshot
            .runs
            .iter()
            .filter(|other| other.run.step() == Some(step))
            .any(|other| other.state != RunState::Finished),
        None => run.state != RunState::Finished,
    }
}

/// Builds the screen. Only the runs of steps that are still open are
/// listed; a step whose every attempt ended normally is left to the intent's
/// page.
pub fn runs_view(snapshot: &Snapshot) -> RunsView {
    let open: Vec<&RunEntry> = snapshot
        .runs
        .iter()
        .filter(|run| is_open(snapshot, run))
        .collect();

    let mut order: Vec<Option<IntentId>> = Vec::new();
    for run in &open {
        if !order.contains(&run.run.intent()) {
            order.push(run.run.intent());
        }
    }
    // Runs that serve no intent yet come last.
    order.sort_by_key(Option::is_none);

    let groups = order
        .into_iter()
        .map(|intent| {
            let runs: Vec<&RunEntry> = open
                .iter()
                .copied()
                .filter(|run| run.run.intent() == intent)
                .collect();
            Group {
                title: match intent.and_then(|id| snapshot.intent(id)) {
                    Some(entry) => entry.intent.title().to_owned(),
                    None if runs.iter().all(|run| run.from_signal.is_some()) => {
                        "From production, no intent yet".to_owned()
                    }
                    None => "No intent yet".to_owned(),
                },
                note: race(&runs),
                rows: runs.iter().map(|run| row(snapshot, run)).collect(),
            }
        })
        .collect();

    let counted = |wanted: StateKind| {
        snapshot
            .runs
            .iter()
            .filter(|run| kind(&run.state) == wanted)
            .count()
    };
    RunsView {
        summary: format!(
            "{} running, {} paused, {} queued.",
            counted(StateKind::Running),
            counted(StateKind::Paused),
            counted(StateKind::Queued)
        ),
        collisions: collisions(snapshot),
        groups,
    }
}

/// Says so when several runs attempt the same step.
fn race(runs: &[&RunEntry]) -> Option<String> {
    let most = runs
        .iter()
        .filter_map(|run| run.run.step())
        .map(|step| {
            runs.iter()
                .filter(|other| other.run.step() == Some(step))
                .collect::<Vec<_>>()
        })
        .max_by_key(Vec::len)
        .filter(|same| same.len() > 1)?;
    let all_agents = most.iter().all(|run| !run.run.author().is_person());
    let who = match (most.len(), all_agents) {
        (2, true) => "two agents".to_owned(),
        (n, true) => format!("{n} agents"),
        (2, false) => "two attempts".to_owned(),
        (n, false) => format!("{n} attempts"),
    };
    Some(format!(
        "Race: {who} on the same step, the best one is kept"
    ))
}

fn state_words(snapshot: &Snapshot, run: &RunEntry) -> String {
    match &run.state {
        RunState::Running => "Running".to_owned(),
        RunState::Paused { .. } => "Paused, needs an answer".to_owned(),
        RunState::Queued { behind, .. } => {
            let number = run
                .run
                .intent()
                .and_then(|id| snapshot.intent(id))
                .and_then(|entry| entry.plan.as_ref())
                .and_then(|plan| plan.steps().iter().position(|s| s.id() == *behind));
            match number {
                Some(index) => format!("Queued behind step {}", index + 1),
                None => "Queued".to_owned(),
            }
        }
        RunState::Finished => {
            // The level its own proof reached, when it left one.
            let level = run.serves.and_then(|criterion| {
                snapshot
                    .proofs
                    .iter()
                    .filter(|proof| {
                        proof.criterion() == criterion
                            && proof.author() == run.run.author()
                            && proof.verdict() == Verdict::Established
                    })
                    .map(|proof| proof.level())
                    .max()
            });
            match level {
                Some(level) => format!("Done, {}", level.label().to_lowercase()),
                None => "Done".to_owned(),
            }
        }
        RunState::Stopped { failing_tests } => format!("Stopped, {}", failing(*failing_tests)),
    }
}

fn row(snapshot: &Snapshot, run: &RunEntry) -> Row {
    Row {
        id: run.run.id(),
        step: run_title(snapshot, run),
        author: run.run.author().name().to_owned(),
        branch: run.run.branch().unwrap_or_default().to_owned(),
        time: run.minutes.map(duration),
        no_time: match run.state {
            RunState::Queued { .. } => "not started",
            _ => "not recorded",
        },
        cost: run.cost_cents.map(cost),
        state: state_words(snapshot, run),
        kind: kind(&run.state),
    }
}

fn collisions(snapshot: &Snapshot) -> Vec<Collision> {
    snapshot
        .runs
        .iter()
        .filter_map(|run| {
            let RunState::Queued {
                behind,
                over: Some(file),
            } = &run.state
            else {
                return None;
            };
            let entry = snapshot.intent(run.run.intent()?)?;
            let ahead = entry
                .plan
                .as_ref()?
                .steps()
                .iter()
                .find(|step| step.id() == *behind)?
                .title();
            let waiting = run_title(snapshot, run);
            let branch = match run.run.branch() {
                Some(branch) => format!(", on branch {branch}"),
                None => String::new(),
            };
            Some(Collision {
                text: format!(
                    "Two runs touch `{}`. \"{waiting}\" is queued behind \"{ahead}\".",
                    file.as_str()
                ),
                prompt: format!(
                    "Start the step \"{waiting}\" of the Tramed intent \"{}\" now{branch}, \
                     without waiting for \"{ahead}\". Both steps touch {}: expect to resolve \
                     conflicts.",
                    entry.intent.title(),
                    file.as_str()
                ),
            })
        })
        .collect()
}

/// The run shown first: the first one that is working, else the first.
pub fn default_run(view: &RunsView) -> Option<RunId> {
    let mut rows = view.groups.iter().flat_map(|group| &group.rows);
    rows.clone()
        .find(|row| row.kind == StateKind::Running)
        .or_else(|| rows.next())
        .map(|row| row.id)
}

/// One run in detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDetail {
    /// "Claude Code · step 3 of 5".
    pub label: String,
    /// What it works on.
    pub title: String,
    /// The intent it serves, when it serves one.
    pub intent: Option<(IntentId, String)>,
    /// The heading of the box that says where it stands.
    pub now_label: &'static str,
    /// Where it stands.
    pub now: String,
    /// The tone of that box.
    pub tone: Tone,
    /// What it did, oldest first.
    pub activity: Vec<Activity>,
    /// The criterion its work is meant to back.
    pub criterion: Option<String>,
    /// How far that criterion's proof is, and what its zone asks for.
    pub proof_so_far: Option<String>,
    /// Whether it can still be steered.
    pub live: bool,
    /// The prompt to take the work over in another session.
    pub handoff_prompt: String,
}

/// Builds the detail of one run. `None` when the run does not exist.
pub fn run_detail(snapshot: &Snapshot, id: RunId) -> Option<RunDetail> {
    let run = snapshot.runs.iter().find(|run| run.run.id() == id)?;
    let author = run.run.author().name();
    let title = run_title(snapshot, run);
    let entry = run.run.intent().and_then(|id| snapshot.intent(id));
    let label = match step_position(snapshot, run) {
        Some(position) => format!("{author} · step {} of {}", position.number, position.of),
        None => author.to_owned(),
    };

    let (now_label, now, tone) = match &run.state {
        RunState::Running => (
            "Now",
            run.now
                .clone()
                .unwrap_or_else(|| "Working. It has not said on what.".to_owned()),
            Tone::Neutral,
        ),
        RunState::Paused { question, .. } => {
            ("Waiting for your answer", question.clone(), Tone::Gap)
        }
        RunState::Queued { .. } => ("Not started", state_words(snapshot, run), Tone::Muted),
        RunState::Finished => ("Ended", state_words(snapshot, run), Tone::Done),
        RunState::Stopped { .. } => ("Ended", state_words(snapshot, run), Tone::Broken),
    };

    let criterion = run.serves.and_then(|id| {
        entry?
            .intent
            .criteria()
            .iter()
            .find(|criterion| criterion.id() == id)
    });
    let proof_so_far = criterion.map(|criterion| {
        let so_far = match snapshot.status(criterion.id()).level() {
            Some(level) => format!("Proof so far: {}.", level.label().to_lowercase()),
            None => "No proof yet.".to_owned(),
        };
        match entry.and_then(|entry| entry.zone.as_ref()) {
            Some(zone) => format!("{so_far} {}.", zone_rule(zone)),
            None => so_far,
        }
    });

    let on_branch = match run.run.branch() {
        Some(branch) => format!(" on branch {branch}"),
        None => String::new(),
    };
    let handoff_prompt = match entry {
        Some(entry) => format!(
            "Take over the step \"{title}\" of the Tramed intent \"{}\"{on_branch}. {author} \
             worked on it so far: read the run's notes in Tramed before you change anything.",
            entry.intent.title()
        ),
        None => format!(
            "Take over \"{title}\"{on_branch}. {author} worked on it so far: read the run's \
             notes in Tramed before you change anything."
        ),
    };

    Some(RunDetail {
        label,
        title,
        intent: entry.map(|entry| (entry.intent.id(), entry.intent.title().to_owned())),
        now_label,
        now,
        tone,
        // Screens do not yet tell "nothing recorded" from "did nothing".
        activity: run.activity.clone().unwrap_or_default(),
        criterion: criterion.map(|criterion| format!("{}.", criterion.statement())),
        proof_so_far,
        live: run.is_live(),
        handoff_prompt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;
    use tramed_core::Error;

    #[test]
    fn the_table_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        assert_eq!(view.summary, "2 running, 1 paused, 1 queued.");

        let groups: Vec<(&str, Option<&str>, usize)> = view
            .groups
            .iter()
            .map(|g| (g.title.as_str(), g.note.as_deref(), g.rows.len()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Guests can check out without an account", None, 3),
                (
                    "Rate-limit the login endpoint",
                    Some("Race: two agents on the same step, the best one is kept"),
                    2
                ),
                ("From production, no intent yet", None, 1),
            ]
        );

        type Shape<'a> = (
            &'a str,
            &'a str,
            &'a str,
            Option<&'a str>,
            Option<&'a str>,
            &'a str,
        );
        let rows: Vec<Shape> = view
            .groups
            .iter()
            .flat_map(|group| &group.rows)
            .map(|r| {
                (
                    r.step.as_str(),
                    r.author.as_str(),
                    r.branch.as_str(),
                    r.time.as_deref(),
                    r.cost.as_deref(),
                    r.state.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Guest payment form",
                    "Claude Code",
                    "guest-checkout-3",
                    Some("14 min"),
                    Some("$0.84"),
                    "Running"
                ),
                (
                    "Order lookup by email link",
                    "Codex",
                    "guest-checkout-4",
                    Some("6 min"),
                    Some("$0.21"),
                    "Paused, needs an answer"
                ),
                (
                    "Confirmation email",
                    "Cursor",
                    "guest-checkout-5",
                    None,
                    None,
                    "Queued behind step 3"
                ),
                (
                    "Close the forwarded-header bypass",
                    "Claude Code",
                    "ratelimit-fix-a",
                    Some("9 min"),
                    Some("$0.52"),
                    "Done, tested"
                ),
                (
                    "Close the forwarded-header bypass",
                    "Codex",
                    "ratelimit-fix-b",
                    Some("11 min"),
                    Some("$0.37"),
                    "Stopped, 2 tests fail"
                ),
                (
                    "Reproduce TypeError in PaymentForm",
                    "Claude Code",
                    "repro-paymentform",
                    Some("2 min"),
                    Some("$0.06"),
                    "Running"
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn costs_are_shown_in_dollars_and_cents() {
        assert_eq!(cost(84), "$0.84");
        assert_eq!(cost(6), "$0.06");
        assert_eq!(cost(131), "$1.31");
        assert_eq!(cost(0), "$0.00");
    }

    #[test]
    fn every_state_has_its_own_marker() {
        let mut classes = vec![
            StateKind::Running.class(),
            StateKind::Paused.class(),
            StateKind::Queued.class(),
            StateKind::Done.class(),
            StateKind::Stopped.class(),
        ];
        classes.sort_unstable();
        classes.dedup();
        assert_eq!(classes.len(), 5);
    }

    #[test]
    fn a_collision_names_the_file_and_both_steps() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        assert_eq!(view.collisions.len(), 1);
        assert_eq!(
            view.collisions[0].text,
            "Two runs touch `src/checkout/payment.ts`. \"Confirmation email\" is queued behind \
             \"Guest payment form\"."
        );
        assert!(view.collisions[0].prompt.starts_with(
            "Start the step \"Confirmation email\" of the Tramed intent \"Guests can check out \
             without an account\" now, on branch guest-checkout-5"
        ));

        for run in &mut snapshot.runs {
            if let RunState::Queued { over, .. } = &mut run.state {
                *over = None;
            }
        }
        assert!(runs_view(&snapshot).collisions.is_empty());
        Ok(())
    }

    #[test]
    fn a_race_with_a_person_is_not_called_agents() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        let maya = snapshot.runs[0].run.author().clone();
        assert!(maya.is_person());
        let codex_attempt = snapshot
            .runs
            .iter()
            .position(|run| run.run.branch() == Some("ratelimit-fix-b"))
            .ok_or(Error::NoCriteria)?;
        let old = &snapshot.runs[codex_attempt];
        let by_hand = tramed_core::Run::start(old.run.id(), maya)
            .for_work(old.run.intent().ok_or(Error::NoCriteria)?, old.run.step())
            .on_branch("ratelimit-fix-b")?;
        snapshot.runs[codex_attempt].run = by_hand;
        let view = runs_view(&snapshot);
        assert_eq!(
            view.groups[1].note.as_deref(),
            Some("Race: two attempts on the same step, the best one is kept")
        );
        Ok(())
    }

    #[test]
    fn the_first_running_run_is_shown_first() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        assert_eq!(default_run(&view), Some(view.groups[0].rows[0].id));

        snapshot.runs.retain(|run| run.state != RunState::Running);
        let view = runs_view(&snapshot);
        assert_eq!(default_run(&view), Some(view.groups[0].rows[0].id));
        assert_eq!(view.groups[0].rows[0].state, "Paused, needs an answer");

        snapshot.runs.clear();
        assert_eq!(default_run(&runs_view(&snapshot)), None);
        Ok(())
    }

    #[test]
    fn the_detail_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        let id = default_run(&view).ok_or(Error::NoCriteria)?;
        let detail = run_detail(&snapshot, id).ok_or(Error::NoCriteria)?;
        assert_eq!(detail.label, "Claude Code · step 3 of 5");
        assert_eq!(detail.title, "Guest payment form");
        assert_eq!(
            detail.intent.as_ref().map(|(_, title)| title.as_str()),
            Some("Guests can check out without an account")
        );
        assert_eq!(
            (detail.now_label, detail.now.as_str()),
            ("Now", "Writing validation tests for the card form")
        );
        assert_eq!(detail.activity.len(), 5);
        assert_eq!(detail.activity[2].text, "Edited 4 files in `src/checkout/`");
        assert_eq!(
            detail.criterion.as_deref(),
            Some("A guest can pay by card and gets a confirmation.")
        );
        assert_eq!(
            detail.proof_so_far.as_deref(),
            Some("Proof so far: explained. Zone `checkout/` needs a passing test and a person.")
        );
        assert!(detail.live);
        assert!(detail.handoff_prompt.starts_with(
            "Take over the step \"Guest payment form\" of the Tramed intent \"Guests can check \
             out without an account\" on branch guest-checkout-3. Claude Code worked on it"
        ));
        Ok(())
    }

    #[test]
    fn a_run_that_is_not_working_says_where_it_stands() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        let details: Vec<RunDetail> = view
            .groups
            .iter()
            .flat_map(|group| &group.rows)
            .filter_map(|row| run_detail(&snapshot, row.id))
            .collect();
        let shape: Vec<(&str, &str, bool)> = details
            .iter()
            .map(|d| (d.now_label, d.now.as_str(), d.live))
            .collect();
        assert_eq!(
            shape[1..],
            [
                (
                    "Waiting for your answer",
                    "Should order links expire after 24 hours or 7 days?",
                    true
                ),
                ("Not started", "Queued behind step 3", false),
                ("Ended", "Done, tested", false),
                ("Ended", "Stopped, 2 tests fail", false),
                (
                    "Now",
                    "Replaying the failing request against a local build",
                    true
                ),
            ]
        );
        // A run outside any intent has no criterion and no step to show.
        let repro = &details[5];
        assert_eq!(repro.label, "Claude Code");
        assert_eq!(
            (repro.intent.clone(), repro.criterion.clone()),
            (None, None)
        );
        assert!(repro.activity.is_empty());
        assert_eq!(run_detail(&snapshot, RunId::new(0)), None);
        Ok(())
    }

    #[test]
    fn a_run_whose_time_nothing_records_is_not_said_to_be_unstarted() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        let view = runs_view(&snapshot);
        let rows = |view: &RunsView| -> Vec<Row> {
            view.groups.iter().flat_map(|g| g.rows.clone()).collect()
        };
        // In the sample, the only runs without a time are the queued ones.
        for row in rows(&view).iter().filter(|row| row.time.is_none()) {
            assert_eq!((row.kind, row.no_time), (StateKind::Queued, "not started"));
        }

        // A real project: a run is running and nothing says for how long.
        for run in &mut snapshot.runs {
            if run.state == RunState::Running {
                run.minutes = None;
            }
        }
        let running: Vec<Row> = rows(&runs_view(&snapshot))
            .into_iter()
            .filter(|row| row.kind == StateKind::Running)
            .collect();
        assert!(!running.is_empty());
        for row in running {
            assert_eq!((row.time, row.no_time), (None, "not recorded"));
        }
        Ok(())
    }
}
