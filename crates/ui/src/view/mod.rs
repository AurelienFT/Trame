//! View-models: pure functions from a [`Snapshot`] to what a screen shows.
//!
//! Everything a screen says that is not fixed copy is decided here, so it can
//! be tested without rendering. User-facing words for verdicts and levels
//! always come from `Verdict::label` and `Level::label`.

pub mod intent;
pub mod overview;
pub mod runs;
pub mod today;
pub mod triage;

use trame_core::{Actor, IntentId, IntentKind, Level, Verdict};

use crate::data::{IntentEntry, RunEntry, Snapshot, Zone};

/// A title with a line of context under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The main line.
    pub title: String,
    /// The context line. Backticks mark code.
    pub meta: String,
    /// The tone of the context line.
    pub tone: Tone,
}

/// Where an action leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The overview.
    Overview,
    /// An intent's page.
    Intent(IntentId),
    /// The triage screen.
    Triage,
    /// The runs screen.
    Runs,
}

/// The colour family of a piece of state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Plain text.
    Neutral,
    /// Secondary text.
    Muted,
    /// The reasoning held.
    Done,
    /// A gap was found, or a person's answer is needed.
    Gap,
    /// A failing case is confirmed.
    Broken,
    /// Work in progress right now.
    Live,
}

impl Tone {
    /// The CSS class that carries the tone's colour.
    pub fn class(self) -> &'static str {
        match self {
            Self::Neutral => "tone-neutral",
            Self::Muted => "tone-muted",
            Self::Done => "tone-done",
            Self::Gap => "tone-gap",
            Self::Broken => "tone-broken",
            Self::Live => "tone-live",
        }
    }
}

/// The tone of a verdict.
pub fn verdict_tone(verdict: Verdict) -> Tone {
    match verdict {
        Verdict::Established => Tone::Done,
        Verdict::Owed => Tone::Muted,
        Verdict::Invalid => Tone::Gap,
        Verdict::Broken => Tone::Broken,
    }
}

/// The CSS class of a verdict's marker. Each verdict has its own shape, so
/// it is never told apart by colour alone.
pub fn verdict_class(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Established => "v-done",
        Verdict::Owed => "v-todo",
        Verdict::Invalid => "v-gap",
        Verdict::Broken => "v-broken",
    }
}

/// "Feature" or "Fix".
pub fn kind_label(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::Feature => "Feature",
        IntentKind::Fix => "Fix",
    }
}

/// A duration in the largest unit that fits: "14 min", "2 h", "3 d".
pub fn duration(minutes: u32) -> String {
    match minutes {
        0..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", minutes / 60),
        _ => format!("{} d", minutes / 1440),
    }
}

/// "1 criterion", "2 criteria".
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The text with its first letter in lower case.
pub fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The text with its first letter in upper case.
pub fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A piece of text, either plain or to be set in the monospace face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// The text.
    pub text: String,
    /// Whether it names code: a path, a branch, a function.
    pub code: bool,
}

/// Splits text on backticks: what sits between a pair names code.
pub fn segments(text: &str) -> Vec<Segment> {
    text.split('`')
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(index, part)| Segment {
            text: part.to_owned(),
            code: index % 2 == 1,
        })
        .collect()
}

/// The counts shown next to the navigation entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavCounts {
    /// Proposals waiting in triage.
    pub triage: usize,
    /// Intents.
    pub intents: usize,
    /// Runs in progress.
    pub live_runs: usize,
}

/// Counts for the navigation.
pub fn nav_counts(snapshot: &Snapshot) -> NavCounts {
    NavCounts {
        triage: snapshot.proposals.len(),
        intents: snapshot.intents.len(),
        live_runs: snapshot.runs.iter().filter(|run| run.is_live()).count(),
    }
}

/// The line under the project's name.
pub fn project_line(snapshot: &Snapshot) -> String {
    format!(
        "{} connected",
        count(snapshot.project.agents_connected, "agent", "agents")
    )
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

/// What a run works on: its plan step's title, or its own title.
pub fn run_title(snapshot: &Snapshot, entry: &RunEntry) -> String {
    step_position(snapshot, entry)
        .map(|position| position.title)
        .or_else(|| entry.title.clone())
        .unwrap_or_else(|| "Untitled run".to_owned())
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

/// Names, without repeats, in the order first seen.
pub fn distinct_names<'a>(actors: impl IntoIterator<Item = &'a Actor>) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for actor in actors {
        if !names.contains(&actor.name()) {
            names.push(actor.name());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;
    use trame_core::{Error, RepoPath};

    fn zone(min_level: Level) -> Result<Zone, Error> {
        Ok(Zone {
            path: RepoPath::parse("checkout/")?,
            min_level,
            person_check: true,
        })
    }

    #[test]
    fn durations_use_the_largest_unit_that_fits() {
        assert_eq!(duration(0), "0 min");
        assert_eq!(duration(14), "14 min");
        assert_eq!(duration(59), "59 min");
        assert_eq!(duration(60), "1 h");
        assert_eq!(duration(120), "2 h");
        assert_eq!(duration(3000), "2 d");
    }

    #[test]
    fn counts_agree_in_number() {
        assert_eq!(count(1, "criterion", "criteria"), "1 criterion");
        assert_eq!(count(0, "criterion", "criteria"), "0 criteria");
        assert_eq!(count(3, "agent", "agents"), "3 agents");
    }

    #[test]
    fn every_verdict_has_its_own_marker() {
        let mut classes: Vec<&str> = Verdict::ALL.into_iter().map(verdict_class).collect();
        classes.dedup();
        assert_eq!(classes, ["v-done", "v-todo", "v-gap", "v-broken"]);
    }

    #[test]
    fn first_letters_change_case() {
        assert_eq!(lower_first("Should it?"), "should it?");
        assert_eq!(upper_first("needs a test"), "Needs a test");
        assert_eq!(lower_first(""), "");
        assert_eq!(upper_first(""), "");
    }

    #[test]
    fn backticks_mark_code() {
        let parts = segments("Two runs touch `src/a.ts`. Done");
        let shape: Vec<(&str, bool)> = parts.iter().map(|s| (s.text.as_str(), s.code)).collect();
        assert_eq!(
            shape,
            [
                ("Two runs touch ", false),
                ("src/a.ts", true),
                (". Done", false)
            ]
        );
        assert_eq!(segments("plain").len(), 1);
        assert!(segments("`code` first")[0].code);
        assert!(segments("").is_empty());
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
    fn user_facing_words_never_carry_internal_codes() {
        for level in Level::ALL {
            assert!(!level.label().contains(level.code()));
        }
        for tone in [Tone::Done, Tone::Gap, Tone::Broken, Tone::Live] {
            assert!(tone.class().starts_with("tone-"));
        }
    }

    #[test]
    fn tallies_match_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let tallies: Vec<Tally> = snapshot
            .intents
            .iter()
            .map(|entry| tally(&snapshot, entry))
            .collect();
        let shape: Vec<(usize, usize, usize, usize)> = tallies
            .iter()
            .map(|t| (t.total, t.done, t.gaps, t.broken))
            .collect();
        assert_eq!(
            shape,
            [
                (4, 2, 1, 0),
                (3, 3, 0, 0),
                (2, 1, 0, 1),
                (2, 0, 0, 0),
                (1, 1, 0, 0)
            ]
        );
        assert_eq!(tallies[0].progress(), "2 of 4 done");
        Ok(())
    }

    #[test]
    fn only_an_approved_unshipped_intent_with_all_criteria_done_is_ready() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let ready: Vec<bool> = snapshot
            .intents
            .iter()
            .map(|entry| ready_to_validate(&snapshot, entry))
            .collect();
        // The coupon fix is ready. The email move has every criterion done
        // but already shipped.
        assert_eq!(ready, [false, true, false, false, false]);
        assert!(!Tally::default().all_done());
        Ok(())
    }

    #[test]
    fn nav_counts_come_from_the_data() -> Result<(), Error> {
        let snapshot = sample::build()?;
        assert_eq!(
            nav_counts(&snapshot),
            NavCounts {
                triage: 7,
                intents: 5,
                live_runs: 3
            }
        );
        assert_eq!(project_line(&snapshot), "3 agents connected");
        Ok(())
    }

    #[test]
    fn a_run_is_named_after_its_step_or_its_own_title() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let titles: Vec<String> = snapshot
            .runs
            .iter()
            .filter(|run| run.is_live())
            .map(|run| run_title(&snapshot, run))
            .collect();
        assert_eq!(
            titles,
            [
                "Guest payment form",
                "Order lookup by email link",
                "Reproduce TypeError in PaymentForm"
            ]
        );
        let form = snapshot.runs.iter().find(|run| run.is_live());
        let position = form.and_then(|run| step_position(&snapshot, run));
        assert_eq!(position.map(|p| (p.number, p.of)), Some((3, 5)));
        Ok(())
    }
}
