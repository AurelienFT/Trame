//! What the Triage screen shows: proposals grouped from signals, waiting
//! for a person. Nothing becomes work until a person accepts it.

use tramed_core::Level;

use super::{count, distinct_names};
use crate::data::{Channel, Proposal, ProposalKind, SignalEntry, Snapshot, Zone};

/// Which proposals to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Every proposal.
    All,
    /// The proposals whose first signal came through this channel.
    From(Channel),
}

/// One filter and how many proposals it keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterChip {
    /// The filter.
    pub filter: Filter,
    /// "Agents 3".
    pub label: String,
}

/// One proposal in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its position among the project's proposals.
    pub index: usize,
    /// Its title.
    pub title: String,
    /// Its kind, how many signals it merges, and where they came from.
    pub meta: String,
}

/// "Fix", "Feature", "Chore", "Audit finding".
pub fn proposal_kind(kind: ProposalKind) -> &'static str {
    match kind {
        ProposalKind::Fix => "Fix",
        ProposalKind::Feature => "Feature",
        ProposalKind::Chore => "Chore",
        ProposalKind::AuditFinding => "Audit finding",
    }
}

fn signals<'a>(snapshot: &'a Snapshot, proposal: &Proposal) -> Vec<&'a SignalEntry> {
    proposal
        .signals
        .iter()
        .filter_map(|id| snapshot.signal(*id))
        .collect()
}

/// The channel a proposal is filed under: the one of its first signal.
fn channel(snapshot: &Snapshot, proposal: &Proposal) -> Option<Channel> {
    signals(snapshot, proposal).first().and_then(|s| s.channel)
}

/// How many raw signals the proposals were grouped from.
pub fn grouped_signals(snapshot: &Snapshot) -> usize {
    snapshot.triage().iter().map(|p| p.signals.len()).sum()
}

/// The line under the title.
pub fn summary(snapshot: &Snapshot) -> String {
    format!(
        "{}, grouped from {}. Nothing becomes work until you accept it.",
        count(snapshot.triage().len(), "proposal", "proposals"),
        count(grouped_signals(snapshot), "raw signal", "raw signals")
    )
}

/// The filters, each with its count.
pub fn filters(snapshot: &Snapshot) -> Vec<FilterChip> {
    let mut chips = vec![FilterChip {
        filter: Filter::All,
        label: format!("All {}", snapshot.triage().len()),
    }];
    for (wanted, word) in [
        (Channel::Agents, "Agents"),
        (Channel::Production, "Production"),
        (Channel::People, "People"),
        (Channel::Audit, "Audit"),
    ] {
        let n = snapshot
            .triage()
            .iter()
            .filter(|proposal| channel(snapshot, proposal) == Some(wanted))
            .count();
        chips.push(FilterChip {
            filter: Filter::From(wanted),
            label: format!("{word} {n}"),
        });
    }
    chips
}

fn merged(proposal: &Proposal) -> String {
    match proposal.signals.len() {
        1 => "1 signal".to_owned(),
        n => format!("{n} signals merged"),
    }
}

/// "twice", "3 times".
fn times(n: u32) -> String {
    match n {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        n => format!("{n} times"),
    }
}

/// The proposals a filter keeps, in order.
pub fn rows(snapshot: &Snapshot, filter: Filter) -> Vec<Row> {
    snapshot
        .triage()
        .iter()
        .enumerate()
        .filter(|(_, proposal)| match filter {
            Filter::All => true,
            Filter::From(wanted) => channel(snapshot, proposal) == Some(wanted),
        })
        .map(|(index, proposal)| {
            let last = if proposal.dismissed_before > 0 {
                format!(
                    "Tramed suggests dismissing: seen and dismissed {}",
                    times(proposal.dismissed_before)
                )
            } else {
                sources(snapshot, proposal).join(", ")
            };
            Row {
                index,
                title: proposal.title.clone(),
                meta: format!(
                    "{} · {} · {last}",
                    proposal_kind(proposal.kind),
                    merged(proposal)
                ),
            }
        })
        .collect()
}

/// Who or what the signals came from, without repeats.
fn sources<'a>(snapshot: &'a Snapshot, proposal: &Proposal) -> Vec<&'a str> {
    distinct_names(
        signals(snapshot, proposal)
            .into_iter()
            .map(|entry| entry.signal.source()),
    )
}

/// One proposal in detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    /// "Proposed intent · Fix".
    pub label: String,
    /// "Proposed fix · 4 signals merged", for narrow screens.
    pub short_label: String,
    /// Its title.
    pub title: String,
    /// What is wrong or wanted.
    pub summary: String,
    /// The heading above the signals.
    pub signals_title: &'static str,
    /// Each signal: its source, and what it says. Backticks mark code.
    pub signals: Vec<(String, String)>,
    /// Each signal in a few words, for narrow screens.
    pub pills: Vec<String>,
    /// The draft criteria.
    pub criteria: Vec<String>,
    /// What its zone will ask for. Backticks mark code.
    pub rules: Vec<String>,
    /// The same in one sentence, for narrow screens.
    pub rule_line: Option<String>,
}

fn test_rule(zone: &Zone) -> &'static str {
    match zone.min_level {
        Level::T0 => "Each criterion needs a claim",
        Level::T1 => "Each criterion needs an explanation from the code",
        Level::T2 => "Each criterion needs a passing test",
        Level::T3 => "Each criterion needs a second check",
        Level::T4 => "Each criterion needs a confirmed fix",
    }
}

/// Builds the detail of the proposal at this position.
pub fn detail(snapshot: &Snapshot, index: usize) -> Option<Detail> {
    let proposal = snapshot.triage().get(index)?;
    let kind = proposal_kind(proposal.kind);
    let entries = signals(snapshot, proposal);
    let mut seen: Vec<&str> = Vec::new();
    let mut pills = Vec::new();
    for entry in &entries {
        let name = entry.signal.source().name();
        if !seen.contains(&name) {
            seen.push(name);
            pills.push(match &entry.detail {
                Some(detail) => format!("{name}, {}", short(detail)),
                None => name.to_owned(),
            });
        }
    }

    let mut rules = Vec::new();
    if let Some(zone) = &proposal.zone {
        rules.push(format!("Zone `{}/`", zone.path.as_str()));
        rules.push(test_rule(zone).to_owned());
        if zone.person_check {
            rules.push("Validated by a person".to_owned());
        }
    }

    Some(Detail {
        label: format!("Proposed intent · {kind}"),
        short_label: format!("Proposed {} · {}", kind.to_lowercase(), merged(proposal)),
        title: proposal.title.clone(),
        summary: proposal.summary.clone(),
        signals_title: if entries.len() > 1 {
            "Why Tramed grouped these"
        } else {
            "Where it comes from"
        },
        signals: entries
            .iter()
            .map(|entry| {
                let text = match &entry.detail {
                    Some(detail) => format!("{}, {detail}", entry.signal.summary()),
                    None => entry.signal.summary().to_owned(),
                };
                (entry.signal.source().name().to_owned(), text)
            })
            .collect(),
        pills,
        criteria: proposal.criteria.clone(),
        rules,
        rule_line: proposal
            .zone
            .as_ref()
            .map(|zone| format!("{} to validate.", super::intent::zone_rule(zone))),
    })
}

/// The first words of a detail: "12 events this week" becomes "12 events".
fn short(detail: &str) -> String {
    detail.split(' ').take(2).collect::<Vec<_>>().join(" ")
}

/// The proposal shown: the one picked if the filter keeps it, else the
/// first of the list.
pub fn selected(rows: &[Row], picked: Option<usize>) -> Option<usize> {
    picked
        .filter(|index| rows.iter().any(|row| row.index == *index))
        .or_else(|| rows.first().map(|row| row.index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;
    use tramed_core::Error;

    #[test]
    fn the_header_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        assert_eq!(
            summary(&snapshot),
            "7 proposals, grouped from 19 raw signals. Nothing becomes work until you accept it."
        );
        let labels: Vec<String> = filters(&snapshot).into_iter().map(|c| c.label).collect();
        assert_eq!(
            labels,
            ["All 7", "Agents 3", "Production 2", "People 1", "Audit 1"]
        );
        Ok(())
    }

    #[test]
    fn the_list_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let all = rows(&snapshot, Filter::All);
        let metas: Vec<&str> = all.iter().map(|row| row.meta.as_str()).collect();
        assert_eq!(
            metas,
            [
                "Fix · 4 signals merged · Sentry, Claude Code, App review, Maya",
                "Feature · 3 signals merged · App review, Maya",
                "Fix · 1 signal · Claude Code",
                "Audit finding · 1 signal · External audit",
                "Chore · 2 signals merged · Codex, Cursor",
                "Feature · 1 signal · Maya",
                "Chore · 7 signals merged · Tramed suggests dismissing: seen and dismissed twice",
            ]
        );
        Ok(())
    }

    #[test]
    fn a_filter_keeps_the_proposals_of_its_channel() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let kept = |channel| -> Vec<usize> {
            rows(&snapshot, Filter::From(channel))
                .iter()
                .map(|row| row.index)
                .collect()
        };
        assert_eq!(kept(Channel::Agents), [2, 4, 6]);
        assert_eq!(kept(Channel::Production), [0, 1]);
        assert_eq!(kept(Channel::People), [5]);
        assert_eq!(kept(Channel::Audit), [3]);
        Ok(())
    }

    #[test]
    fn the_selection_follows_the_filter() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let all = rows(&snapshot, Filter::All);
        assert_eq!(selected(&all, None), Some(0));
        assert_eq!(selected(&all, Some(4)), Some(4));
        let people = rows(&snapshot, Filter::From(Channel::People));
        assert_eq!(selected(&people, Some(4)), Some(5));
        assert_eq!(selected(&[], Some(4)), None);
        Ok(())
    }

    #[test]
    fn the_detail_matches_the_sample() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let d = detail(&snapshot, 0).ok_or(Error::NoCriteria)?;
        assert_eq!(d.label, "Proposed intent · Fix");
        assert_eq!(d.short_label, "Proposed fix · 4 signals merged");
        assert_eq!(d.signals_title, "Why Tramed grouped these");
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            d.signals,
            [
                pair("Sentry", "400 on `/orders/lookup`, 12 events this week"),
                pair(
                    "Claude Code",
                    "Noted during the guest checkout run: the link is built by string concatenation"
                ),
                pair("App review", "\"Never received a working order link\""),
                pair(
                    "Maya",
                    "A customer with a plus address cannot open their order"
                ),
            ]
        );
        assert_eq!(
            d.pills,
            ["Sentry, 12 events", "Claude Code", "App review", "Maya"]
        );
        assert_eq!(d.criteria.len(), 3);
        assert_eq!(
            d.rules,
            [
                "Zone `orders/`",
                "Each criterion needs a passing test",
                "Validated by a person"
            ]
        );
        assert_eq!(
            d.rule_line.as_deref(),
            Some("Zone `orders/` needs a passing test and a person to validate.")
        );
        Ok(())
    }

    #[test]
    fn a_proposal_without_zone_or_criteria_shows_neither() -> Result<(), Error> {
        let snapshot = sample::build()?;
        let d = detail(&snapshot, 5).ok_or(Error::NoCriteria)?;
        assert_eq!(d.label, "Proposed intent · Feature");
        assert_eq!(d.short_label, "Proposed feature · 1 signal");
        assert_eq!(d.signals_title, "Where it comes from");
        assert!(d.criteria.is_empty() && d.rules.is_empty());
        assert_eq!(d.rule_line, None);
        assert_eq!(detail(&snapshot, 7), None);
        Ok(())
    }

    #[test]
    fn earlier_dismissals_are_counted_in_words() {
        assert_eq!(times(1), "once");
        assert_eq!(times(2), "twice");
        assert_eq!(times(5), "5 times");
        assert_eq!(proposal_kind(ProposalKind::AuditFinding), "Audit finding");
    }
}
