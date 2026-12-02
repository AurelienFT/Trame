//! What the Overview screen shows.

use tramed_core::IntentId;

use super::{
    Item, Target, Tone, count, distinct_names, duration, kind_label, lower_first,
    ready_to_validate, run_title, step_position, tally,
};
use crate::data::{Channel, IntentEntry, Origin, RunEntry, RunState, Snapshot};

/// The whole screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    /// The line under the title.
    pub summary: String,
    /// What waits for a person.
    pub needs_you: Vec<Need>,
    /// One thread per intent, from intent to production.
    pub threads: Vec<Thread>,
    /// Runs in progress.
    pub live_runs: Vec<Item>,
    /// Signals seen in production that are not an intent yet.
    pub production: Vec<Item>,
    /// The latest decisions, newest first.
    pub decisions: Vec<Item>,
}

/// One "needs you" card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// What kind of thing waits.
    pub label: &'static str,
    /// How many.
    pub count: usize,
    /// One sentence of context.
    pub text: String,
    /// The action offered, when there is something to act on.
    pub action: Option<(&'static str, Target)>,
}

/// The five stages every intent goes through, in order.
pub const STAGES: [&str; 5] = ["Intent", "Plan", "Runs", "Proof", "Shipped"];

/// Where an intent stands at one stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Behind it.
    Past,
    /// Where the work is now.
    Current,
    /// Every criterion is done; a person can validate.
    Ready,
    /// A failing case is confirmed.
    Broken,
    /// Not reached.
    Future,
}

/// One intent's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// The intent.
    pub id: IntentId,
    /// Its title.
    pub title: String,
    /// Its kind and where it came from.
    pub origin: String,
    /// One entry per stage of [`STAGES`].
    pub stages: [Stage; 5],
    /// Where it stands, in a few words.
    pub status: String,
    /// The tone of the status.
    pub tone: Tone,
    /// A line of context under the status.
    pub detail: String,
}

/// Builds the screen from a snapshot.
pub fn overview(snapshot: &Snapshot) -> Overview {
    Overview {
        summary: summary(snapshot),
        needs_you: needs_you(snapshot),
        threads: snapshot
            .intents
            .iter()
            .map(|entry| thread(snapshot, entry))
            .collect(),
        live_runs: live_runs(snapshot),
        production: production(snapshot),
        decisions: decisions(snapshot, 2),
    }
}

fn summary(snapshot: &Snapshot) -> String {
    let live = snapshot.runs.iter().filter(|run| run.is_live()).count();
    let mut parts = vec![
        format!(
            "{} in flight",
            count(snapshot.intents.len(), "intent", "intents")
        ),
        format!("{} live", count(live, "run", "runs")),
    ];
    let last_shipped = snapshot
        .intents
        .iter()
        .filter_map(|entry| entry.delivery)
        .map(|delivery| delivery.minutes_ago)
        .min();
    if let Some(minutes) = last_shipped {
        parts.push(format!("last shipped {} ago", duration(minutes)));
    }
    parts.join(", ")
}

fn needs_you(snapshot: &Snapshot) -> Vec<Need> {
    let ready: Vec<&IntentEntry> = snapshot
        .intents
        .iter()
        .filter(|entry| ready_to_validate(snapshot, entry))
        .collect();
    let grouped: usize = snapshot.triage().iter().map(|p| p.signals.len()).sum();
    let questions: Vec<(&RunEntry, &str)> = snapshot
        .runs
        .iter()
        .filter_map(|run| match &run.state {
            RunState::Paused { question, .. } => Some((run, question.as_str())),
            _ => None,
        })
        .collect();

    vec![
        Need {
            label: "Ready to validate",
            count: ready.len(),
            text: if ready.is_empty() {
                "No intent has every criterion done yet.".to_owned()
            } else {
                "Every criterion has the proof its zone asks for.".to_owned()
            },
            action: ready
                .first()
                .map(|entry| ("Review the proofs", Target::Intent(entry.intent.id()))),
        },
        Need {
            label: "Signals to triage",
            count: snapshot.triage().len(),
            text: if snapshot.proposals.is_none() {
                // Not "none waiting": nobody knows.
                "Signals are not grouped into proposals yet.".to_owned()
            } else if snapshot.triage().is_empty() {
                "No proposal is waiting.".to_owned()
            } else {
                format!(
                    "Grouped from {}: {}.",
                    count(grouped, "raw signal", "raw signals"),
                    channels(snapshot).join(", ")
                )
            },
            action: (!snapshot.triage().is_empty()).then_some(("Open triage", Target::Triage)),
        },
        Need {
            label: "Waiting on a decision",
            count: questions.len(),
            text: match questions.first() {
                Some((run, question)) => {
                    format!(
                        "{} asks: {}",
                        run.run.author().name(),
                        lower_first(question)
                    )
                }
                None => "No run is waiting for an answer.".to_owned(),
            },
            action: (!questions.is_empty()).then_some(("Answer the run", Target::Runs)),
        },
    ]
}

/// The families the grouped signals come from, in a fixed order.
fn channels(snapshot: &Snapshot) -> Vec<&'static str> {
    let grouped: Vec<Channel> = snapshot
        .triage()
        .iter()
        .flat_map(|proposal| &proposal.signals)
        .filter_map(|id| snapshot.signal(*id))
        .filter_map(|entry| entry.channel)
        .collect();
    [
        (Channel::Agents, "agents"),
        (Channel::Production, "production"),
        (Channel::People, "people"),
        (Channel::Audit, "audits"),
    ]
    .into_iter()
    .filter(|(channel, _)| grouped.contains(channel))
    .map(|(_, word)| word)
    .collect()
}

fn origin(entry: &IntentEntry) -> String {
    let by = entry.intent.proposed_by().name();
    let from = match entry.origin {
        Some(Origin::Signals(n)) => {
            format!("from {}", count(n, "merged signal", "merged signals"))
        }
        Some(Origin::ProductionError) => "from a production error".to_owned(),
        Some(Origin::Written) => format!("written by {by}"),
        Some(Origin::DuringRun) => format!("proposed by {by} during a run"),
        // Where it came from is not recorded. Who proposed it is.
        None => format!("proposed by {by}"),
    };
    format!("{} · {from}", kind_label(entry.intent.kind()))
}

fn thread(snapshot: &Snapshot, entry: &IntentEntry) -> Thread {
    use Stage::{Broken, Current, Future, Past, Ready};

    let tally = tally(snapshot, entry);
    let runs: Vec<&RunEntry> = snapshot
        .runs
        .iter()
        .filter(|run| run.run.intent() == Some(entry.intent.id()))
        .collect();

    let (stages, status, tone, detail) = if let Some(delivery) = entry.delivery {
        let authors: Vec<_> = runs.iter().map(|run| run.run.author()).collect();
        let by_hand = !authors.is_empty() && authors.iter().all(|author| author.is_person());
        let names = distinct_names(authors).join(", ");
        (
            [Past; 5],
            format!("Shipped {} ago", duration(delivery.minutes_ago)),
            Tone::Neutral,
            match (names.is_empty(), by_hand) {
                (true, _) => "No run recorded".to_owned(),
                (false, true) => format!("Coded by hand · {names}"),
                (false, false) => format!("Coded by {names}"),
            },
        )
    } else if tally.broken > 0 {
        (
            [Past, Past, Past, Broken, Future],
            format!("{} broken", count(tally.broken, "criterion", "criteria")),
            Tone::Broken,
            "A failing case is confirmed".to_owned(),
        )
    } else if ready_to_validate(snapshot, entry) {
        (
            [Past, Past, Past, Ready, Future],
            "Ready to validate".to_owned(),
            Tone::Done,
            format!("{} of {} criteria done", tally.done, tally.total),
        )
    } else if !runs.is_empty() {
        let (status, tone, detail) = run_status(snapshot, &runs, tally.progress());
        ([Past, Past, Current, Future, Future], status, tone, detail)
    } else if let Some(plan) = &entry.plan {
        let steps = count(plan.steps().len(), "step", "steps");
        (
            [Past, Current, Future, Future, Future],
            "Plan drafted".to_owned(),
            Tone::Neutral,
            if entry.intent.is_approved() {
                format!("{steps}, not started")
            } else {
                format!("{steps}, waiting for your OK")
            },
        )
    } else if entry.intent.is_approved() {
        (
            [Current, Future, Future, Future, Future],
            "Approved".to_owned(),
            Tone::Neutral,
            "No plan yet".to_owned(),
        )
    } else {
        (
            [Current, Future, Future, Future, Future],
            "Proposed".to_owned(),
            Tone::Neutral,
            "Waiting for your approval".to_owned(),
        )
    };

    Thread {
        id: entry.intent.id(),
        title: entry.intent.title().to_owned(),
        origin: origin(entry),
        stages,
        status,
        tone,
        detail,
    }
}

/// The status of an intent that has runs: the one working now, else the one
/// that waits for an answer, else how far the criteria are.
fn run_status(snapshot: &Snapshot, runs: &[&RunEntry], progress: String) -> (String, Tone, String) {
    let step = |run: &RunEntry| {
        step_position(snapshot, run).map(|p| format!("step {} of {}", p.number, p.of))
    };
    let author = |run: &RunEntry| run.run.author().name().to_owned();

    if let Some(run) = runs.iter().find(|run| run.state == RunState::Running) {
        let status = match step(run) {
            Some(step) => format!("Running, {step}"),
            None => "Running".to_owned(),
        };
        let detail = match run.minutes {
            Some(minutes) => format!("{} · {}", author(run), duration(minutes)),
            None => author(run),
        };
        return (status, Tone::Neutral, detail);
    }
    if let Some(run) = runs
        .iter()
        .find(|run| matches!(run.state, RunState::Paused { .. }))
    {
        let detail = match step(run) {
            Some(step) => format!("{} · {step}", author(run)),
            None => author(run),
        };
        return ("Paused, needs an answer".to_owned(), Tone::Gap, detail);
    }
    (
        format!("To do, {progress}"),
        Tone::Neutral,
        "No run in progress".to_owned(),
    )
}

fn live_runs(snapshot: &Snapshot) -> Vec<Item> {
    snapshot
        .runs
        .iter()
        .filter(|run| run.is_live())
        .map(|run| {
            let author = run.run.author().name();
            let (meta, tone) = match &run.state {
                RunState::Paused { .. } => {
                    (format!("{author} · paused, needs your answer"), Tone::Gap)
                }
                _ => {
                    let mut parts = vec![author.to_owned()];
                    if run.from_signal.is_some() {
                        parts.push("started from a production signal".to_owned());
                    } else if let Some(branch) = run.run.branch() {
                        parts.push(format!("`{branch}`"));
                    }
                    if let Some(minutes) = run.minutes {
                        parts.push(duration(minutes));
                    }
                    (parts.join(" · "), Tone::Muted)
                }
            };
            Item {
                title: run_title(snapshot, run),
                meta,
                tone,
            }
        })
        .collect()
}

/// Production signals that are not an intent yet: the ones a run is
/// reproducing, and the one that leads each proposal in triage.
fn production(snapshot: &Snapshot) -> Vec<Item> {
    snapshot
        .signals
        .iter()
        .filter(|entry| entry.channel == Some(Channel::Production))
        .filter_map(|entry| {
            let id = entry.signal.id();
            let reproducing = snapshot
                .runs
                .iter()
                .find(|run| run.is_live() && run.from_signal == Some(id));
            let leads_a_proposal = snapshot
                .triage()
                .iter()
                .any(|proposal| proposal.signals.first() == Some(&id));
            let state = match reproducing {
                Some(run) if run.run.author().is_person() => {
                    format!("{} is reproducing it", run.run.author().name())
                }
                Some(_) => "an agent is reproducing it".to_owned(),
                None if leads_a_proposal => "waiting in triage".to_owned(),
                None => return None,
            };
            let mut parts = vec![entry.signal.source().name().to_owned()];
            parts.extend(entry.detail.clone());
            parts.push(state);
            Some(Item {
                title: entry.signal.summary().to_owned(),
                meta: parts.join(" · "),
                tone: Tone::Muted,
            })
        })
        .collect()
}

/// The prompt that asks an agent to turn a sentence into an intent with
/// draft criteria. `None` when there is nothing to draft from.
pub fn draft_prompt(description: &str) -> Option<String> {
    let description = description.trim();
    (!description.is_empty()).then(|| {
        format!(
            "Propose a Tramed intent for this, with checkable criteria, and stop there. \
             A person approves the intent before any work starts.\n\n{description}"
        )
    })
}

/// The latest decisions, newest first.
pub fn decisions(snapshot: &Snapshot, limit: usize) -> Vec<Item> {
    snapshot
        .decisions
        .iter()
        .rev()
        .take(limit)
        .map(|entry| {
            let author = entry.decision.author();
            let verb = if author.is_person() {
                "Decided"
            } else {
                "Recorded"
            };
            let mut meta = format!("{verb} by {}", author.name());
            let intent = entry.intent.and_then(|id| snapshot.intent(id));
            if entry.in_memory {
                meta.push_str(" · given to every new run");
            } else if let Some(intent) = intent {
                meta.push_str(" · ");
                meta.push_str(intent.intent.title());
            }
            Item {
                title: entry.decision.choice().to_owned(),
                meta,
                tone: Tone::Muted,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Delivery, sample};
    use tramed_core::Error;

    #[test]
    fn the_summary_counts_what_exists() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        assert_eq!(
            overview(&snapshot).summary,
            "5 intents in flight, 3 runs live, last shipped 2 h ago"
        );
        for entry in &mut snapshot.intents {
            entry.delivery = None;
        }
        assert_eq!(
            overview(&snapshot).summary,
            "5 intents in flight, 3 runs live"
        );
        Ok(())
    }

    #[test]
    fn needs_you_cards_match_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let needs = overview(&snapshot).needs_you;
        let shape: Vec<(&str, usize, &str)> = needs
            .iter()
            .map(|need| (need.label, need.count, need.text.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                (
                    "Ready to validate",
                    1,
                    "Every criterion has the proof its zone asks for."
                ),
                (
                    "Signals to triage",
                    7,
                    "Grouped from 19 raw signals: agents, production, people, audits."
                ),
                (
                    "Waiting on a decision",
                    1,
                    "Codex asks: should order links expire after 24 hours or 7 days?"
                ),
            ]
        );
        let coupons = snapshot.intents[1].intent.id();
        assert_eq!(
            needs[0].action,
            Some(("Review the proofs", Target::Intent(coupons)))
        );
        Ok(())
    }

    #[test]
    fn an_empty_card_offers_no_action_and_says_so() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        snapshot.proposals = Some(Vec::new());
        snapshot.runs.clear();
        snapshot.proofs.clear();
        for need in overview(&snapshot).needs_you {
            assert_eq!(need.count, 0, "{}", need.label);
            assert_eq!(need.action, None, "{}", need.label);
            assert!(!need.text.is_empty());
        }
        Ok(())
    }

    #[test]
    fn threads_match_the_sample() -> Result<(), Error> {
        use Stage::{Broken, Current, Future, Past, Ready};
        let snapshot = sample::build()?;
        let threads = overview(&snapshot).threads;
        let shape: Vec<(&str, [Stage; 5], &str, &str)> = threads
            .iter()
            .map(|t| {
                (
                    t.origin.as_str(),
                    t.stages,
                    t.status.as_str(),
                    t.detail.as_str(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                (
                    "Feature · from 3 merged signals",
                    [Past, Past, Current, Future, Future],
                    "Running, step 3 of 5",
                    "Claude Code · 14 min"
                ),
                (
                    "Fix · from a production error",
                    [Past, Past, Past, Ready, Future],
                    "Ready to validate",
                    "3 of 3 criteria done"
                ),
                (
                    "Feature · written by Maya",
                    [Past, Past, Past, Broken, Future],
                    "1 criterion broken",
                    "A failing case is confirmed"
                ),
                (
                    "Feature · proposed by Cursor during a run",
                    [Past, Current, Future, Future, Future],
                    "Plan drafted",
                    "4 steps, waiting for your OK"
                ),
                (
                    "Chore · written by Maya",
                    [Past; 5],
                    "Shipped 2 h ago",
                    "Coded by hand · Maya"
                ),
            ]
        );
        assert_eq!(threads[1].tone, Tone::Done);
        assert_eq!(threads[2].tone, Tone::Broken);
        Ok(())
    }

    #[test]
    fn work_by_an_agent_is_not_called_by_hand() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        snapshot.intents[1].delivery = Some(Delivery { minutes_ago: 5 });
        let thread = &overview(&snapshot).threads[1];
        assert_eq!(thread.status, "Shipped 5 min ago");
        assert_eq!(thread.detail, "Coded by Claude Code");
        Ok(())
    }

    #[test]
    fn a_thread_without_a_running_run_says_what_it_waits_for() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        snapshot.runs.retain(|run| run.state != RunState::Running);
        let paused = &overview(&snapshot).threads[0];
        assert_eq!(paused.status, "Paused, needs an answer");
        assert_eq!(paused.tone, Tone::Gap);
        assert_eq!(paused.detail, "Codex · step 4 of 5");

        snapshot.runs.retain(|run| !run.is_live());
        let idle = &overview(&snapshot).threads[0];
        assert_eq!(idle.status, "To do, 2 of 4 done");

        snapshot.runs.clear();
        snapshot.intents[0].plan = None;
        let no_plan = &overview(&snapshot).threads[0];
        assert_eq!(no_plan.status, "Approved");
        assert_eq!(no_plan.stages[0], Stage::Current);
        let pending = &overview(&snapshot).threads[3];
        assert_eq!(pending.status, "Plan drafted");
        Ok(())
    }

    #[test]
    fn a_draft_prompt_needs_a_description() {
        assert_eq!(draft_prompt("   "), None);
        let prompt = draft_prompt("  Let guests pay  ").unwrap_or_default();
        assert!(prompt.ends_with("\n\nLet guests pay"));
        assert!(prompt.contains("A person approves the intent"));
    }

    #[test]
    fn side_lists_match_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = overview(&snapshot);
        let lines = |items: &[Item]| -> Vec<(String, String)> {
            items
                .iter()
                .map(|item| (item.title.clone(), item.meta.clone()))
                .collect()
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            lines(&view.live_runs),
            [
                pair(
                    "Guest payment form",
                    "Claude Code · `guest-checkout-3` · 14 min"
                ),
                pair(
                    "Order lookup by email link",
                    "Codex · paused, needs your answer"
                ),
                pair(
                    "Reproduce TypeError in PaymentForm",
                    "Claude Code · started from a production signal · 2 min"
                ),
            ]
        );
        assert_eq!(view.live_runs[1].tone, Tone::Gap);
        assert_eq!(
            lines(&view.production),
            [
                pair(
                    "TypeError in PaymentForm",
                    "Sentry · 38 events since the last deploy · an agent is reproducing it"
                ),
                pair(
                    "400 on `/orders/lookup`",
                    "Sentry · 12 events this week · waiting in triage"
                ),
                pair(
                    "\"Can't change the shipping address after ordering\"",
                    "App review · waiting in triage"
                ),
            ]
        );
        assert_eq!(
            lines(&view.decisions),
            [
                pair(
                    "Coupons stack additively, capped at 100%.",
                    "Recorded by Claude Code · Cart total is wrong with stacked coupons"
                ),
                pair(
                    "Guest orders keep the email only, no account row.",
                    "Decided by Maya · given to every new run"
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn triage_that_nothing_records_is_not_said_to_be_empty() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        snapshot.proposals = Some(Vec::new());
        let empty = overview(&snapshot);
        snapshot.proposals = None;
        let unrecorded = overview(&snapshot);
        let text = |view: &Overview| {
            view.needs_you
                .iter()
                .find(|need| need.label == "Signals to triage")
                .map(|need| need.text.clone())
        };
        assert_eq!(text(&empty).as_deref(), Some("No proposal is waiting."));
        assert_eq!(
            text(&unrecorded).as_deref(),
            Some("Signals are not grouped into proposals yet.")
        );
        Ok(())
    }
}
