//! What an intent's page shows: its criteria, its plan, its decisions, and
//! the proof behind one criterion.

use tramed_core::{
    Actor, Approval, Basis, CriterionId, Evidence, IntentId, Level, Moment, Proof, StepId, Verdict,
};

use super::{
    Item, Shown, Tone, count, duration, kind_label, lower_first, ready_to_validate, shown, tally,
};
use crate::data::{IntentEntry, Origin, RunEntry, RunState, Snapshot, Zone};

/// The page of one intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentView {
    /// The intent.
    pub id: IntentId,
    /// "Intents / Feature".
    pub crumb: String,
    /// Its title.
    pub title: String,
    /// Why it exists.
    pub reason: String,
    /// Short facts under the reason. Backticks mark code.
    pub facts: Vec<String>,
    /// Kind and zone rule in one line, for narrow screens.
    pub phone_line: String,
    /// Whether a person can validate it now.
    pub can_validate: bool,
    /// Why not, or what validating means.
    pub validate_note: String,
    /// The verdict on the intent as a whole.
    pub verdict: Verdict,
    /// "To do, 2 of 4 done".
    pub progress: String,
    /// One row per criterion.
    pub criteria: Vec<CriterionRow>,
    /// One row per plan step.
    pub steps: Vec<StepRow>,
    /// The decisions recorded in this intent.
    pub decisions: Vec<Item>,
}

/// One criterion in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionRow {
    /// The criterion.
    pub id: CriterionId,
    /// The checkable statement.
    pub statement: String,
    /// What backs it or what is missing. Backticks mark code.
    pub note: String,
    /// The verdict to show.
    pub verdict: Verdict,
    /// The level reached and what the zone still asks for.
    pub chip: Option<String>,
}

/// One step of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    /// Its position, starting at 1.
    pub number: usize,
    /// Its title.
    pub title: String,
    /// Where it stands and who works on it.
    pub state: String,
    /// The tone of the state.
    pub tone: Tone,
    /// Whether a run is working on it right now.
    pub running: bool,
}

/// Builds the page of an intent. `None` when the intent does not exist.
pub fn intent_view(snapshot: &Snapshot, id: IntentId) -> Option<IntentView> {
    let entry = snapshot.intent(id)?;
    let intent = &entry.intent;
    let tally = tally(snapshot, entry);
    let verdict = if tally.all_done() {
        Verdict::Established
    } else if tally.broken > 0 {
        Verdict::Broken
    } else {
        Verdict::Owed
    };
    let can_validate = ready_to_validate(snapshot, entry);
    let open = tally.total - tally.done;
    let validate_note = if let Some(delivery) = entry.delivery {
        format!("Shipped {} ago", duration(delivery.minutes_ago))
    } else if !intent.is_approved() {
        "Locked: the intent is not approved yet".to_owned()
    } else if tally.total == 0 {
        "Locked: the intent has no criteria".to_owned()
    } else if open == 1 {
        "Locked: 1 criterion is not done yet".to_owned()
    } else if open > 1 {
        format!("Locked: {open} criteria are not done yet")
    } else {
        "Every criterion is done. Shipping is your call.".to_owned()
    };

    Some(IntentView {
        id,
        crumb: format!("Intents / {}", kind_label(intent.kind())),
        title: intent.title().to_owned(),
        reason: intent.reason().to_owned(),
        facts: facts(entry),
        phone_line: match &entry.zone {
            Some(zone) => format!(
                "{} · {}",
                kind_label(intent.kind()),
                lower_first(&zone_rule(zone))
            ),
            None => kind_label(intent.kind()).to_owned(),
        },
        can_validate,
        validate_note,
        verdict,
        progress: format!("{}, {}", verdict.label(), tally.progress()),
        criteria: intent
            .criteria()
            .iter()
            .map(|criterion| criterion_row(snapshot, entry, criterion.id(), criterion.statement()))
            .collect(),
        steps: steps(snapshot, entry),
        decisions: decisions(snapshot, id),
    })
}

fn facts(entry: &IntentEntry) -> Vec<String> {
    let by = entry.intent.proposed_by().name();
    let mut facts = vec![match entry.origin {
        Some(Origin::Signals(n)) => {
            format!("From {}", count(n, "merged signal", "merged signals"))
        }
        Some(Origin::ProductionError) => "From a production error".to_owned(),
        Some(Origin::Written) => format!("Written by {by}"),
        Some(Origin::DuringRun) => format!("Proposed by {by} during a run"),
        // Where it came from is not recorded. Who proposed it is.
        None => format!("Proposed by {by}"),
    }];
    facts.push(match entry.intent.approval() {
        Approval::Approved { by } => format!("Approved by {}", by.name()),
        Approval::Pending => "Waiting for a person's approval".to_owned(),
    });
    facts.extend(entry.zone.as_ref().map(zone_rule));
    facts
}

/// "Zone `checkout/` needs a passing test and a person".
pub fn zone_rule(zone: &Zone) -> String {
    let person = if zone.person_check {
        " and a person"
    } else {
        ""
    };
    format!(
        "Zone `{}/` needs {}{person}",
        zone.path.as_str(),
        match zone.min_level {
            Level::T0 => "a claim",
            Level::T1 => "an explanation from the code",
            Level::T2 => "a passing test",
            Level::T3 => "a second check",
            Level::T4 => "a confirmed fix",
        }
    )
}

/// The level reached and what the zone still asks for: "Tested",
/// "Explained, needs a test", "Needs a test".
pub fn level_chip(shown: Shown) -> Option<String> {
    let needs = shown.needs.map(|level| match level {
        Level::T0 => "needs a claim",
        Level::T1 => "needs an explanation",
        Level::T2 => "needs a test",
        Level::T3 => "needs a second check",
        Level::T4 => "needs a confirmed fix",
    });
    match (shown.level, needs) {
        (Some(level), Some(needs)) => Some(format!("{}, {needs}", level.label())),
        (Some(level), None) => Some(level.label().to_owned()),
        (None, Some(needs)) => Some(super::upper_first(needs)),
        (None, None) => None,
    }
}

fn criterion_shown(snapshot: &Snapshot, entry: &IntentEntry, id: CriterionId) -> Shown {
    let status = snapshot.status(id);
    shown(status.verdict(), status.level(), entry.zone.as_ref())
}

fn criterion_row(
    snapshot: &Snapshot,
    entry: &IntentEntry,
    id: CriterionId,
    statement: &str,
) -> CriterionRow {
    let status = snapshot.status(id);
    let shown = criterion_shown(snapshot, entry, id);
    let working = snapshot
        .runs
        .iter()
        .any(|run| run.serves == Some(id) && run.state == RunState::Running);
    let deciding = match status.basis() {
        Basis::Proof { proof, .. } => snapshot.proofs.iter().find(|p| p.id() == *proof),
        Basis::NoProof => None,
    };

    let note = match status.basis() {
        _ if shown.verdict == Verdict::Owed && working => {
            if shown.needs == Some(Level::T2) {
                "A run is producing the test now".to_owned()
            } else {
                "A run is working on it now".to_owned()
            }
        }
        Basis::NoProof => status.owed().unwrap_or_default(),
        _ => deciding.map(backing).unwrap_or_default(),
    };

    CriterionRow {
        id,
        statement: statement.to_owned(),
        note,
        verdict: shown.verdict,
        chip: level_chip(shown),
    }
}

/// When the proof that decides a criterion was played: the commit and how
/// long before `now`. `None` without a proof.
///
/// It is always said, even for a proof played a moment ago: an old proof
/// must look old (decision 0007).
pub fn played(snapshot: &Snapshot, criterion: CriterionId, now: Moment) -> Option<String> {
    let status = snapshot.status(criterion);
    let (commit, recorded) = (status.played_at()?, status.recorded_at()?);
    let due = snapshot
        .project
        .play_again_after_days
        .is_some_and(|days| status.is_due(now, days));
    Some(format!(
        "Proof played at `{}`, {}{}",
        commit.short(),
        recorded.ago(now),
        if due { ": due to be played again" } else { "" }
    ))
}

/// One line on what the deciding proof rests on.
fn backing(proof: &Proof) -> String {
    let Some(evidence) = proof.evidence().last() else {
        return String::new();
    };
    match (evidence, proof.verdict()) {
        (Evidence::CodeCitation { explanation, .. }, Verdict::Invalid) => {
            format!("Gap: {}", lower_first(explanation))
        }
        (Evidence::Reproduction { .. }, _) => match proof.raised_by().last() {
            Some(by) => format!("Reproduced by {}, end to end", second(by)),
            None => "Reproduced end to end".to_owned(),
        },
        _ => evidence_line(evidence, proof.verdict()),
    }
}

/// "a second agent", or the person's name.
fn second(actor: &Actor) -> String {
    if actor.is_person() {
        actor.name().to_owned()
    } else {
        "a second agent".to_owned()
    }
}

/// What one piece of evidence says, in a sentence.
fn evidence_line(evidence: &Evidence, verdict: Verdict) -> String {
    let failing = matches!(verdict, Verdict::Invalid | Verdict::Broken);
    match evidence {
        Evidence::Claim { note } => note.clone(),
        Evidence::CodeCitation { explanation, .. } => explanation.clone(),
        Evidence::Test { name } if failing => format!("Test `{name}` fails"),
        Evidence::Test { name } => format!("Test `{name}` passes"),
        Evidence::Reproduction { report } => report.clone(),
        Evidence::FixConfirmed { failing_test } => {
            format!("Test `{failing_test}` failed before the fix and passes now")
        }
    }
}

fn steps(snapshot: &Snapshot, entry: &IntentEntry) -> Vec<StepRow> {
    let Some(plan) = &entry.plan else {
        return Vec::new();
    };
    let number_of = |id: StepId| {
        plan.steps()
            .iter()
            .position(|s| s.id() == id)
            .map(|i| i + 1)
    };
    plan.steps()
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let run = snapshot
                .runs
                .iter()
                .filter(|run| run.run.step() == Some(step.id()))
                .min_by_key(|run| state_rank(&run.state));
            let (state, tone) = match run {
                Some(run) => step_state(run, number_of),
                None => ("Not started".to_owned(), Tone::Muted),
            };
            StepRow {
                number: index + 1,
                title: step.title().to_owned(),
                state,
                tone,
                running: run.is_some_and(|run| run.state == RunState::Running),
            }
        })
        .collect()
}

/// Which run speaks for a step when several attempted it.
fn state_rank(state: &RunState) -> u8 {
    match state {
        RunState::Running => 0,
        RunState::Paused { .. } => 1,
        RunState::Finished => 2,
        RunState::Stopped { .. } => 3,
        RunState::Queued { .. } => 4,
    }
}

fn step_state(run: &RunEntry, number_of: impl Fn(StepId) -> Option<usize>) -> (String, Tone) {
    let author = run.run.author();
    let name = author.name();
    match &run.state {
        RunState::Running => (format!("Running · {name}"), Tone::Neutral),
        RunState::Paused { .. } => (format!("Paused, needs an answer · {name}"), Tone::Gap),
        RunState::Queued { behind, .. } => (
            match number_of(*behind) {
                Some(number) => format!("Queued behind step {number} · {name}"),
                None => format!("Queued · {name}"),
            },
            Tone::Muted,
        ),
        // The same contract for work by hand; it is only named as such.
        RunState::Finished if author.is_person() => {
            (format!("Done · {name}, by hand"), Tone::Muted)
        }
        RunState::Finished => (format!("Done · {name}"), Tone::Muted),
        RunState::Stopped { failing_tests } => (
            format!("Stopped, {} · {name}", failing(*failing_tests)),
            Tone::Broken,
        ),
    }
}

/// "2 tests fail".
pub fn failing(tests: u32) -> String {
    if tests == 1 {
        "1 test fails".to_owned()
    } else {
        format!("{tests} tests fail")
    }
}

fn decisions(snapshot: &Snapshot, id: IntentId) -> Vec<Item> {
    snapshot
        .decisions
        .iter()
        .filter(|entry| entry.intent == Some(id))
        .map(|entry| {
            let author = entry.decision.author().name();
            let meta = if entry.in_memory {
                format!("{author} · added to project memory")
            } else {
                let reason = entry.decision.reason().trim_end_matches('.');
                format!("{author} · reason: {}", lower_first(reason))
            };
            Item {
                title: entry.decision.choice().to_owned(),
                meta,
                tone: Tone::Muted,
            }
        })
        .collect()
}

/// The criterion shown first: the first one that is done, else the first.
pub fn default_criterion(view: &IntentView) -> Option<CriterionId> {
    view.criteria
        .iter()
        .find(|row| row.verdict == Verdict::Established)
        .or(view.criteria.first())
        .map(|row| row.id)
}

/// The proof behind one criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// The criterion's statement.
    pub statement: String,
    /// The verdict to show.
    pub verdict: Verdict,
    /// The level reached, and by whom when someone else raised it.
    pub chip: Option<String>,
    /// What is missing, when the criterion is not done.
    pub owed: Option<String>,
    /// The argument from the code. Backticks mark code.
    pub reasoning: Option<String>,
    /// The commit the cited code is pinned at, abbreviated.
    pub commit: Option<String>,
    /// Where the cited code lives.
    pub citations: Vec<String>,
    /// Tests, reproductions and claims.
    pub evidence: Vec<Item>,
    /// What it relies on without proving it.
    pub assumptions: Vec<Item>,
    /// What independent checks it passed, or that there was none.
    pub checks: String,
    /// The prompt that asks an agent to challenge it again.
    pub challenge_prompt: String,
}

/// Builds the certificate of one criterion of an intent.
pub fn certificate(
    snapshot: &Snapshot,
    intent: IntentId,
    criterion: CriterionId,
) -> Option<Certificate> {
    let entry = snapshot.intent(intent)?;
    let statement = entry
        .intent
        .criteria()
        .iter()
        .find(|c| c.id() == criterion)?
        .statement();
    let status = snapshot.status(criterion);
    let shown = criterion_shown(snapshot, entry, criterion);
    let proofs: Vec<&Proof> = snapshot
        .proofs
        .iter()
        .filter(|proof| proof.criterion() == criterion)
        .collect();

    let mut explanations = Vec::new();
    let mut citations = Vec::new();
    let mut evidence = Vec::new();
    let mut checkers: Vec<&Actor> = Vec::new();
    for proof in &proofs {
        let mut raisers = proof.raised_by().iter();
        for (index, piece) in proof.evidence().iter().enumerate() {
            // The first piece is the author's; each later one came with a raise.
            let by = if index == 0 {
                proof.author()
            } else {
                raisers.next().unwrap_or(proof.author())
            };
            match piece {
                Evidence::CodeCitation {
                    location,
                    explanation,
                } => {
                    explanations.push(explanation.as_str());
                    citations.push(location.clone());
                }
                Evidence::Reproduction { .. } => {
                    checkers.push(by);
                    let who = if by.is_person() { "who" } else { "which" };
                    evidence.push(Item {
                        title: evidence_line(piece, proof.verdict()),
                        meta: format!(
                            "{} · by {}, {who} did not write the code",
                            piece.supports().label(),
                            by.name()
                        ),
                        tone: Tone::Muted,
                    });
                }
                Evidence::Claim { .. } => evidence.push(Item {
                    title: evidence_line(piece, proof.verdict()),
                    meta: format!("{} · by {}", piece.supports().label(), by.name()),
                    tone: Tone::Muted,
                }),
                Evidence::Test { .. } | Evidence::FixConfirmed { .. } => evidence.push(Item {
                    title: evidence_line(piece, proof.verdict()),
                    meta: format!("{} · run by {}", piece.supports().label(), by.name()),
                    tone: Tone::Muted,
                }),
            }
        }
    }

    let chip = match (shown.level, shown.needs, checkers.last()) {
        (Some(level), None, Some(by)) if level >= Level::T3 => {
            Some(format!("{} by {}", level.label(), second(by)))
        }
        _ => level_chip(shown),
    };
    let checks = if checkers.is_empty() {
        "No one other than the author has checked it yet.".to_owned()
    } else {
        format!(
            "An end-to-end reproduction by {}.",
            super::distinct_names(checkers).join(", ")
        )
    };

    Some(Certificate {
        statement: statement.to_owned(),
        verdict: shown.verdict,
        chip,
        owed: match shown.verdict {
            Verdict::Established => None,
            _ => status
                .owed()
                .or_else(|| level_chip(shown).map(|chip| format!("{chip}."))),
        },
        reasoning: (!explanations.is_empty()).then(|| explanations.join(" ")),
        commit: proofs
            .iter()
            .find(|proof| {
                proof
                    .evidence()
                    .iter()
                    .any(|e| matches!(e, Evidence::CodeCitation { .. }))
            })
            .map(|proof| proof.commit().as_str().chars().take(7).collect()),
        citations,
        evidence,
        assumptions: snapshot
            .assumptions
            .iter()
            .flatten()
            .filter(|assumption| assumption.criterion == criterion)
            .map(|assumption| Item {
                title: assumption.statement.clone(),
                meta: format!(
                    "Declared by {}. Not proved here.",
                    assumption.declared_by.name()
                ),
                tone: Tone::Muted,
            })
            .collect(),
        checks,
        challenge_prompt: format!(
            "Challenge the proof of this Tramed criterion as someone who did not write the code. \
             Look for a failing case, and attach what you find to the criterion as a proof.\n\n\
             Intent: {}\nCriterion: {statement}",
            entry.intent.title()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;
    use tramed_core::{Error, RepoPath};

    fn guest(snapshot: &Snapshot) -> Option<IntentView> {
        intent_view(snapshot, snapshot.intents.first()?.intent.id())
    }

    #[test]
    fn the_header_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        assert_eq!(view.crumb, "Intents / Feature");
        assert_eq!(
            view.phone_line,
            "Feature · zone `checkout/` needs a passing test and a person"
        );
        assert_eq!(
            view.facts,
            [
                "From 3 merged signals",
                "Approved by Maya",
                "Zone `checkout/` needs a passing test and a person"
            ]
        );
        assert!(!view.can_validate);
        assert_eq!(view.validate_note, "Locked: 2 criteria are not done yet");
        assert_eq!(view.verdict, Verdict::Owed);
        assert_eq!(view.progress, "To do, 2 of 4 done");
        Ok(())
    }

    #[test]
    fn criteria_rows_match_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let shape: Vec<(&str, Verdict, Option<&str>)> = view
            .criteria
            .iter()
            .map(|row| (row.note.as_str(), row.verdict, row.chip.as_deref()))
            .collect();
        assert_eq!(
            shape,
            [
                (
                    "A run is producing the test now",
                    Verdict::Owed,
                    Some("Explained, needs a test")
                ),
                (
                    "Reproduced by a second agent, end to end",
                    Verdict::Established,
                    Some("Double-checked")
                ),
                (
                    "Gap: the argument does not cover addresses with a plus sign",
                    Verdict::Invalid,
                    Some("Explained, needs a test")
                ),
                (
                    "Test `checkout-e2e` passes",
                    Verdict::Established,
                    Some("Tested")
                ),
            ]
        );
        assert_eq!(default_criterion(&view), Some(view.criteria[1].id));
        Ok(())
    }

    #[test]
    fn a_criterion_without_proof_says_so() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let autocomplete = snapshot.intents[3].intent.id();
        let view = intent_view(&snapshot, autocomplete).ok_or(Error::NoCriteria)?;
        for row in &view.criteria {
            assert_eq!(row.verdict, Verdict::Owed);
            assert_eq!(row.note, "No proof yet.");
            assert_eq!(row.chip.as_deref(), Some("Needs a test"));
        }
        assert_eq!(view.validate_note, "Locked: the intent is not approved yet");
        assert_eq!(view.facts[1], "Waiting for a person's approval");
        assert_eq!(default_criterion(&view), Some(view.criteria[0].id));
        Ok(())
    }

    #[test]
    fn validation_unlocks_only_when_every_criterion_is_done() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        let ids: Vec<IntentId> = snapshot.intents.iter().map(|e| e.intent.id()).collect();
        let notes: Vec<(bool, String)> = ids
            .iter()
            .filter_map(|id| intent_view(&snapshot, *id))
            .map(|view| (view.can_validate, view.validate_note))
            .collect();
        let expect = |can: bool, note: &str| (can, note.to_owned());
        assert_eq!(
            notes,
            [
                expect(false, "Locked: 2 criteria are not done yet"),
                expect(true, "Every criterion is done. Shipping is your call."),
                expect(false, "Locked: 1 criterion is not done yet"),
                expect(false, "Locked: the intent is not approved yet"),
                expect(false, "Shipped 2 h ago"),
            ]
        );
        assert_eq!(
            intent_view(&snapshot, ids[2]).map(|v| v.progress),
            Some("Broken, 1 of 2 done".to_owned())
        );
        snapshot.intents.clear();
        assert_eq!(intent_view(&snapshot, ids[0]), None);
        Ok(())
    }

    #[test]
    fn plan_rows_match_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let shape: Vec<(usize, &str, bool)> = view
            .steps
            .iter()
            .map(|step| (step.number, step.state.as_str(), step.running))
            .collect();
        assert_eq!(
            shape,
            [
                (1, "Done · Maya, by hand", false),
                (2, "Done · Claude Code", false),
                (3, "Running · Claude Code", true),
                (4, "Paused, needs an answer · Codex", false),
                (5, "Queued behind step 3 · Cursor", false),
            ]
        );
        assert_eq!(view.steps[3].tone, Tone::Gap);

        let autocomplete = snapshot.intents[3].intent.id();
        let idle = intent_view(&snapshot, autocomplete).ok_or(Error::NoCriteria)?;
        assert!(idle.steps.iter().all(|step| step.state == "Not started"));
        Ok(())
    }

    #[test]
    fn a_raced_step_shows_the_run_that_finished() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let rate_limit = snapshot.intents[2].intent.id();
        let view = intent_view(&snapshot, rate_limit).ok_or(Error::NoCriteria)?;
        assert_eq!(view.steps[1].state, "Done · Claude Code");
        assert_eq!(failing(1), "1 test fails");
        assert_eq!(failing(2), "2 tests fail");
        Ok(())
    }

    #[test]
    fn decisions_say_who_and_why() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let metas: Vec<&str> = view.decisions.iter().map(|d| d.meta.as_str()).collect();
        assert_eq!(
            metas,
            [
                "Claude Code · reason: one place to keep payment validation",
                "Maya · added to project memory"
            ]
        );
        Ok(())
    }

    #[test]
    fn zone_rules_and_chips_use_plain_words() -> Result<(), Error> {
        let zone = Zone {
            path: RepoPath::parse("payments")?,
            min_level: Level::T3,
            person_check: false,
        };
        assert_eq!(zone_rule(&zone), "Zone `payments/` needs a second check");
        let chips: Vec<Option<String>> = [
            shown(Verdict::Owed, None, None),
            shown(Verdict::Owed, None, Some(&zone)),
            shown(Verdict::Established, Some(Level::T2), Some(&zone)),
            shown(Verdict::Established, Some(Level::T3), Some(&zone)),
        ]
        .into_iter()
        .map(level_chip)
        .collect();
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            chips,
            [
                None,
                some("Needs a second check"),
                some("Tested, needs a second check"),
                some("Double-checked")
            ]
        );
        for chip in chips.into_iter().flatten() {
            for level in Level::ALL {
                assert!(!chip.contains(level.code()), "{chip}");
            }
        }
        Ok(())
    }

    #[test]
    fn the_certificate_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let cert = certificate(&snapshot, view.id, view.criteria[1].id).ok_or(Error::NoCriteria)?;
        assert_eq!(
            cert.statement,
            "No account row is created for a guest order"
        );
        assert_eq!(cert.verdict, Verdict::Established);
        assert_eq!(
            cert.chip.as_deref(),
            Some("Double-checked by a second agent")
        );
        assert_eq!(cert.owed, None);
        assert_eq!(
            cert.reasoning.as_deref(),
            Some(
                "Guest orders are written by `createGuestOrder`, which never calls \
                 `createAccount`. The orders table accepts an empty account reference."
            )
        );
        assert_eq!(cert.commit.as_deref(), Some("a41f9c2"));
        assert_eq!(
            cert.citations,
            [
                "src/checkout/guest.ts:41-78",
                "db/migrations/0042_orders_account_optional.sql"
            ]
        );
        let evidence: Vec<(&str, &str)> = cert
            .evidence
            .iter()
            .map(|item| (item.title.as_str(), item.meta.as_str()))
            .collect();
        assert_eq!(
            evidence,
            [
                (
                    "Test `guest-order-no-account` passes",
                    "Tested · run by Claude Code"
                ),
                (
                    "A guest order placed on the preview created 0 account rows",
                    "Double-checked · by Codex, which did not write the code"
                ),
            ]
        );
        assert_eq!(cert.assumptions.len(), 1);
        assert_eq!(
            cert.assumptions[0].meta,
            "Declared by Maya. Not proved here."
        );
        assert_eq!(cert.checks, "An end-to-end reproduction by Codex.");
        assert!(cert.challenge_prompt.ends_with(
            "Intent: Guests can check out without an account\n\
             Criterion: No account row is created for a guest order"
        ));
        Ok(())
    }

    #[test]
    fn a_certificate_never_hides_what_is_missing() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let gap = certificate(&snapshot, view.id, view.criteria[2].id).ok_or(Error::NoCriteria)?;
        assert_eq!(gap.verdict, Verdict::Invalid);
        assert_eq!(
            gap.owed.as_deref(),
            Some("A gap was found in the reasoning.")
        );
        assert_eq!(
            gap.checks,
            "No one other than the author has checked it yet."
        );

        let autocomplete = snapshot.intents[3].intent.id();
        let idle = intent_view(&snapshot, autocomplete).ok_or(Error::NoCriteria)?;
        let none = certificate(&snapshot, idle.id, idle.criteria[0].id).ok_or(Error::NoCriteria)?;
        assert_eq!(none.owed.as_deref(), Some("No proof yet."));
        assert!(none.evidence.is_empty() && none.reasoning.is_none());

        // A criterion of another intent is not found under this one.
        assert_eq!(certificate(&snapshot, view.id, idle.criteria[0].id), None);
        Ok(())
    }

    #[test]
    fn a_proof_below_the_zone_level_owes_that_level() -> Result<(), Error> {
        let mut snapshot = sample::build()?;
        // Raise the bar of the checkout zone above what the last criterion has.
        if let Some(zone) = snapshot.intents[0].zone.as_mut() {
            zone.min_level = Level::T3;
        }
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let row = &view.criteria[3];
        assert_eq!(row.verdict, Verdict::Owed);
        assert_eq!(row.chip.as_deref(), Some("Tested, needs a second check"));
        let cert = certificate(&snapshot, view.id, row.id).ok_or(Error::NoCriteria)?;
        assert_eq!(cert.owed.as_deref(), Some("Tested, needs a second check."));
        Ok(())
    }

    #[test]
    fn a_proved_criterion_says_the_commit_and_the_age_of_its_proof() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let view = guest(&snapshot).ok_or(Error::NoCriteria)?;
        let proved = view
            .criteria
            .iter()
            .find(|row| snapshot.status(row.id).played_at().is_some())
            .ok_or(Error::NoCriteria)?;
        let recorded = snapshot
            .status(proved.id)
            .recorded_at()
            .ok_or(Error::NoCriteria)?;
        let later = Moment::from_unix_seconds(recorded.unix_seconds() + 12 * 86_400);
        assert_eq!(
            played(&snapshot, proved.id, later).as_deref(),
            Some("Proof played at `a41f9c2`, 12 days ago")
        );
        assert_eq!(
            played(&snapshot, proved.id, recorded).as_deref(),
            Some("Proof played at `a41f9c2`, just now")
        );

        // Past the project's limit, the line of a "Done" says the proof is
        // due. The "Done" stays: nothing reopens a criterion.
        let mut reminding = snapshot.clone();
        reminding.project.play_again_after_days = Some(10);
        let done = view
            .criteria
            .iter()
            .find(|row| snapshot.status(row.id).verdict() == Verdict::Established)
            .ok_or(Error::NoCriteria)?;
        let played_on = snapshot
            .status(done.id)
            .recorded_at()
            .ok_or(Error::NoCriteria)?;
        let after = |days: u64| Moment::from_unix_seconds(played_on.unix_seconds() + days * 86_400);
        let line = played(&reminding, done.id, after(12)).unwrap_or_default();
        assert!(
            line.ends_with(", 12 days ago: due to be played again"),
            "{line}"
        );
        let line = played(&reminding, done.id, after(9)).unwrap_or_default();
        assert!(line.ends_with(", 9 days ago"), "{line}");
        // Without a limit, never.
        let line = played(&snapshot, done.id, after(400)).unwrap_or_default();
        assert!(line.ends_with("days ago"), "{line}");
        assert_eq!(snapshot.status(done.id).verdict(), Verdict::Established);

        // Without a proof there is nothing to date.
        let autocomplete = snapshot.intents[3].intent.id();
        let unproved = intent_view(&snapshot, autocomplete).ok_or(Error::NoCriteria)?;
        assert_eq!(played(&snapshot, unproved.criteria[0].id, later), None);
        Ok(())
    }
}
