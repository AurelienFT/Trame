//! What the phone shows first: only what needs a person today. A phone is
//! for deciding, not for producing.

use tramed_core::IntentId;

use super::triage::grouped_signals;
use super::{
    Item, count, duration, kind_label, ready_to_validate, run_title, step_position, tally,
};
use crate::data::{RunState, Snapshot};

/// The Today screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Today {
    /// The project's name.
    pub project: String,
    /// "3 things need you".
    pub things: String,
    /// Intents a person can validate.
    pub ready: Vec<Ready>,
    /// Runs that wait for an answer.
    pub questions: Vec<Question>,
    /// The triage queue: its title and what it was grouped from.
    pub triage: Option<(String, String)>,
    /// Runs working right now.
    pub live: Vec<Item>,
}

/// An intent that waits for validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// The intent.
    pub id: IntentId,
    /// Its title.
    pub title: String,
    /// "Fix · 3 of 3 criteria done".
    pub meta: String,
}

/// A run that asks something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// "Codex is paused".
    pub label: String,
    /// What it asks.
    pub question: String,
    /// "Order lookup by email link · step 4 of 5".
    pub meta: String,
    /// The answers it offers.
    pub options: Vec<String>,
}

/// Builds the Today screen.
pub fn today(snapshot: &Snapshot) -> Today {
    let ready: Vec<Ready> = snapshot
        .intents
        .iter()
        .filter(|entry| ready_to_validate(snapshot, entry))
        .map(|entry| {
            let tally = tally(snapshot, entry);
            Ready {
                id: entry.intent.id(),
                title: entry.intent.title().to_owned(),
                meta: format!(
                    "{} · {} of {} criteria done",
                    kind_label(entry.intent.kind()),
                    tally.done,
                    tally.total
                ),
            }
        })
        .collect();

    let questions: Vec<Question> = snapshot
        .runs
        .iter()
        .filter_map(|run| {
            let RunState::Paused { question, options } = &run.state else {
                return None;
            };
            let title = run_title(snapshot, run);
            Some(Question {
                label: format!("{} is paused", run.run.author().name()),
                question: question.clone(),
                meta: match step_position(snapshot, run) {
                    Some(p) => format!("{title} · step {} of {}", p.number, p.of),
                    None => title,
                },
                options: options.clone(),
            })
        })
        .collect();

    let triage = (!snapshot.triage().is_empty()).then(|| {
        (
            format!(
                "{} in triage",
                count(snapshot.triage().len(), "proposal", "proposals")
            ),
            format!(
                "Grouped from {}",
                count(grouped_signals(snapshot), "signal", "signals")
            ),
        )
    });

    let live = snapshot
        .runs
        .iter()
        .filter(|run| run.state == RunState::Running)
        .map(|run| {
            let author = run.run.author().name();
            Item {
                title: run_title(snapshot, run),
                meta: match run.minutes {
                    Some(minutes) => format!("{author} · {}", duration(minutes)),
                    None => author.to_owned(),
                },
                tone: super::Tone::Muted,
            }
        })
        .collect();

    let things = ready.len() + questions.len() + usize::from(triage.is_some());
    Today {
        project: snapshot.project.name.clone(),
        things: match things {
            0 => "Nothing needs you".to_owned(),
            1 => "1 thing needs you".to_owned(),
            n => format!("{n} things need you"),
        },
        ready,
        questions,
        triage,
        live,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;
    use tramed_core::Error;

    #[test]
    fn today_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = today(&snapshot);
        assert_eq!(view.project, "storefront");
        assert_eq!(view.things, "3 things need you");
        assert_eq!(view.ready.len(), 1);
        assert_eq!(
            view.ready[0].title,
            "Cart total is wrong with stacked coupons"
        );
        assert_eq!(view.ready[0].meta, "Fix · 3 of 3 criteria done");
        assert_eq!(
            view.questions,
            [Question {
                label: "Codex is paused".to_owned(),
                question: "Should order links expire after 24 hours or 7 days?".to_owned(),
                meta: "Order lookup by email link · step 4 of 5".to_owned(),
                options: vec!["24 hours".to_owned(), "7 days".to_owned()],
            }]
        );
        assert_eq!(
            view.triage,
            Some((
                "7 proposals in triage".to_owned(),
                "Grouped from 19 signals".to_owned()
            ))
        );
        let live: Vec<(&str, &str)> = view
            .live
            .iter()
            .map(|item| (item.title.as_str(), item.meta.as_str()))
            .collect();
        assert_eq!(
            live,
            [
                ("Guest payment form", "Claude Code · 14 min"),
                ("Reproduce TypeError in PaymentForm", "Claude Code · 2 min"),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_quiet_day_says_so() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        snapshot.proposals = Some(Vec::new());
        snapshot.runs.clear();
        snapshot.proofs.clear();
        let view = today(&snapshot);
        assert_eq!(view.things, "Nothing needs you");
        assert!(view.ready.is_empty() && view.questions.is_empty() && view.live.is_empty());
        assert_eq!(view.triage, None);

        let mut one = sample::build()?;
        one.proposals = Some(Vec::new());
        one.proofs.clear();
        assert_eq!(today(&one).things, "1 thing needs you");
        Ok(())
    }
}
