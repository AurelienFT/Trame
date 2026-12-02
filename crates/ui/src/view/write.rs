//! What a person writes in a project: an intent and its criteria, an
//! approval, a signal.

use tramed_core::{ActorKind, Approval, IntentId, IntentKind};

use super::Item;
use crate::data::Snapshot;

/// The kinds of intent a person chooses from, with what each means.
pub const KINDS: [(IntentKind, &str, &str); 3] = [
    (IntentKind::Feature, "Feature", "Something new"),
    (IntentKind::Fix, "Fix", "Something that is wrong"),
    (
        IntentKind::Chore,
        "Chore",
        "Upkeep, with no change in behaviour",
    ),
];

/// The kind chosen in a form, from its value.
pub fn kind_from(value: &str) -> IntentKind {
    KINDS
        .iter()
        .find(|(_, label, _)| *label == value)
        .map_or(IntentKind::Feature, |(kind, _, _)| *kind)
}

/// The criteria typed in one box, one per line. Blank lines are dropped, and
/// so is a list mark at the start of a line, since people paste lists.
pub fn criteria_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| {
            let line = line.trim();
            let unmarked = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("• "))
                .unwrap_or(line);
            unmarked.trim().to_owned()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

/// Where an intent stands with a person's approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalView {
    /// Approved by this person.
    Approved(String),
    /// Waiting, and it can be approved now.
    Ready {
        /// What approving means here.
        note: String,
    },
    /// Waiting, and it cannot be approved yet.
    NotYet(&'static str),
}

/// What the approval box of an intent shows. `None` when there is no such
/// intent.
pub fn approval(snapshot: &Snapshot, id: IntentId) -> Option<ApprovalView> {
    let intent = &snapshot.intent(id)?.intent;
    Some(match intent.approval() {
        Approval::Approved { by } => ApprovalView::Approved(by.name().to_owned()),
        Approval::Pending if intent.criteria().is_empty() => ApprovalView::NotYet(
            "Add at least one criterion first: approving an intent is agreeing to what it must satisfy.",
        ),
        Approval::Pending => {
            let n = intent.criteria().len();
            let criteria = if n == 1 {
                "its criterion is the right one".to_owned()
            } else {
                format!("its {n} criteria are the right ones")
            };
            ApprovalView::Ready {
                note: format!(
                    "Approving says this is worth doing and that {criteria}. Only a person can."
                ),
            }
        }
    })
}

/// The signals filed on the project, latest first, with who filed each.
pub fn filed(snapshot: &Snapshot) -> Vec<Item> {
    snapshot
        .signals
        .iter()
        .rev()
        .map(|entry| {
            let source = entry.signal.source();
            let who = match source.kind() {
                ActorKind::Person => source.name().to_owned(),
                ActorKind::Agent => format!("{}, an agent", source.name()),
                ActorKind::Integration => format!("{}, a tool", source.name()),
            };
            Item {
                title: entry.signal.summary().to_owned(),
                meta: format!("Filed by {who}"),
                tone: super::Tone::Muted,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use tramed_core::{Actor, Error, Intent, Signal, SignalId};

    use super::*;
    use crate::data::IntentEntry;

    fn snapshot_with(intent: Intent) -> Snapshot {
        Snapshot::recorded(
            "p",
            vec![IntentEntry::recorded(intent, None)],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    fn proposed() -> Result<Intent, Error> {
        Intent::propose(
            IntentId::new(1),
            IntentKind::Feature,
            "Guest checkout",
            "Fewer drop-offs",
            Actor::agent("claude")?,
        )
    }

    #[test]
    fn criteria_are_one_per_line_without_blanks_or_list_marks() {
        let typed = "- A guest order creates no account\n\n  * The guest gets a receipt  \n• Third\nPlain\n   \n";
        assert_eq!(
            criteria_lines(typed),
            [
                "A guest order creates no account",
                "The guest gets a receipt",
                "Third",
                "Plain"
            ]
        );
        assert!(criteria_lines("  \n\n").is_empty());
        // A dash inside a sentence is kept.
        assert_eq!(criteria_lines("Works off-line"), ["Works off-line"]);
    }

    #[test]
    fn the_kind_comes_from_the_forms_value_and_defaults_to_a_feature() {
        assert_eq!(kind_from("Fix"), IntentKind::Fix);
        assert_eq!(kind_from("Chore"), IntentKind::Chore);
        assert_eq!(kind_from("Feature"), IntentKind::Feature);
        assert_eq!(kind_from("anything else"), IntentKind::Feature);
    }

    #[test]
    fn an_intent_without_criteria_cannot_be_approved_yet_and_says_why() -> Result<(), Error> {
        let snapshot = snapshot_with(proposed()?);
        let Some(ApprovalView::NotYet(why)) = approval(&snapshot, IntentId::new(1)) else {
            return Err(Error::NoCriteria);
        };
        assert!(why.starts_with("Add at least one criterion first"), "{why}");
        assert_eq!(approval(&snapshot, IntentId::new(9)), None);
        Ok(())
    }

    #[test]
    fn an_intent_with_criteria_waits_for_a_person_then_says_who_approved() -> Result<(), Error> {
        use tramed_core::CriterionId;
        let mut intent = proposed()?;
        intent.propose_criterion(
            CriterionId::new(1),
            "No account row",
            Actor::agent("claude")?,
        )?;
        let one = approval(&snapshot_with(intent.clone()), IntentId::new(1));
        assert_eq!(
            one,
            Some(ApprovalView::Ready {
                note: "Approving says this is worth doing and that its criterion is the right \
                       one. Only a person can."
                    .to_owned()
            })
        );
        intent.propose_criterion(CriterionId::new(2), "A receipt", Actor::agent("claude")?)?;
        let Some(ApprovalView::Ready { note }) =
            approval(&snapshot_with(intent.clone()), IntentId::new(1))
        else {
            return Err(Error::NoCriteria);
        };
        assert!(note.contains("its 2 criteria are the right ones"), "{note}");

        intent.approve(&Actor::person("Ada")?)?;
        assert_eq!(
            approval(&snapshot_with(intent), IntentId::new(1)),
            Some(ApprovalView::Approved("Ada".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn signals_are_listed_latest_first_with_who_filed_them() -> Result<(), Error> {
        let snapshot = Snapshot::recorded(
            "p",
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![
                Signal::file(SignalId::new(1), "Slow page", Actor::agent("claude")?)?,
                Signal::file(SignalId::new(2), "Typo", Actor::person("Ada")?)?,
                Signal::file(SignalId::new(3), "Alert", Actor::integration("ci")?)?,
            ],
        );
        let listed: Vec<(String, String)> = filed(&snapshot)
            .into_iter()
            .map(|item| (item.title, item.meta))
            .collect();
        assert_eq!(
            listed,
            [
                ("Alert".to_owned(), "Filed by ci, a tool".to_owned()),
                ("Typo".to_owned(), "Filed by Ada".to_owned()),
                (
                    "Slow page".to_owned(),
                    "Filed by claude, an agent".to_owned()
                ),
            ]
        );
        Ok(())
    }
}
