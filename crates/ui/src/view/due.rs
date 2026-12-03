//! Proofs that are due to be played again (decision 0007), and the
//! project's settings about proofs.

use tramed_core::Moment;

use super::{Item, Target, Tone, count};
use crate::data::Snapshot;

/// A criterion whose proof is due, as a row that leads to its intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueRow {
    /// Where the row leads.
    pub target: Target,
    /// The criterion and what its state rests on.
    pub item: Item,
}

/// What to say above the list. `None` when the project asks for no
/// reminder: then there is no list at all, which is not "nothing is due".
pub fn due_note(snapshot: &Snapshot) -> Option<String> {
    let days = snapshot.project.play_again_after_days?;
    Some(format!(
        "A \"Done\" whose proof was played more than {} ago.",
        count(days as usize, "day", "days")
    ))
}

/// The criteria whose proof is due as of `now`, oldest proof first.
pub fn due_rows(snapshot: &Snapshot, now: Moment) -> Vec<DueRow> {
    snapshot
        .due(now)
        .into_iter()
        .map(|due| {
            let statement = snapshot
                .intent(due.intent)
                .and_then(|entry| {
                    entry
                        .intent
                        .criteria()
                        .iter()
                        .find(|criterion| criterion.id() == due.criterion)
                })
                .map(|criterion| criterion.statement().to_owned())
                .unwrap_or_default();
            let how = if due.tests.is_empty() {
                "CI cannot play it. Play it again yourself, or in your own agent session."
                    .to_owned()
            } else {
                format!(
                    "CI plays it when it runs {}.",
                    due.tests
                        .iter()
                        .map(|test| format!("`{test}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            DueRow {
                target: Target::Intent(due.intent),
                item: Item {
                    title: statement,
                    meta: format!("{}. {how}", due.status.summary(now)),
                    tone: Tone::Muted,
                },
            }
        })
        .collect()
}

/// What a person typed as the number of days, read. `Ok(None)`: no
/// reminder.
pub fn days_from(typed: &str) -> Result<Option<u32>, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    match typed.parse::<u32>() {
        Ok(days) if (1..=3650).contains(&days) => Ok(Some(days)),
        _ => Err("Give a number of days between 1 and 3650, or nothing for no reminder."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ProjectClient, sample::SampleClient};

    #[test]
    fn a_project_without_a_reminder_has_no_list_at_all() -> Result<(), Box<dyn std::error::Error>> {
        let snapshot = SampleClient.snapshot()?;
        assert_eq!(snapshot.project.play_again_after_days, None);
        assert_eq!(due_note(&snapshot), None);
        assert!(due_rows(&snapshot, Moment::from_unix_seconds(u64::MAX / 2)).is_empty());
        Ok(())
    }

    #[test]
    fn what_is_due_says_its_age_and_how_it_can_be_played() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut snapshot = SampleClient.snapshot()?;
        snapshot.project.play_again_after_days = Some(1);
        assert_eq!(
            due_note(&snapshot).as_deref(),
            Some("A \"Done\" whose proof was played more than 1 day ago.")
        );
        // Long after the sample's proofs were played.
        let newest = snapshot
            .proofs
            .iter()
            .map(|proof| proof.recorded_at().unix_seconds())
            .max()
            .unwrap_or_default();
        let later = Moment::from_unix_seconds(newest + 40 * 86_400);
        let rows = due_rows(&snapshot, later);
        assert!(!rows.is_empty());
        for row in &rows {
            assert!(matches!(row.target, Target::Intent(_)));
            assert!(!row.item.title.is_empty());
            assert!(row.item.meta.starts_with("Done · "), "{}", row.item.meta);
            assert!(row.item.meta.contains("days ago"), "{}", row.item.meta);
            assert!(
                row.item.meta.contains("CI plays it when it runs `")
                    || row.item.meta.contains("CI cannot play it."),
                "{}",
                row.item.meta
            );
        }
        // Nothing is due the moment it was played.
        let then = Moment::from_unix_seconds(newest);
        assert!(due_rows(&snapshot, then).len() < rows.len() || rows.is_empty());
        snapshot.project.play_again_after_days = Some(30);
        assert_eq!(
            due_note(&snapshot).as_deref(),
            Some("A \"Done\" whose proof was played more than 30 days ago.")
        );
        Ok(())
    }

    #[test]
    fn the_number_of_days_is_read_from_what_was_typed() {
        assert_eq!(days_from(""), Ok(None));
        assert_eq!(days_from("  "), Ok(None));
        assert_eq!(days_from(" 30 "), Ok(Some(30)));
        assert_eq!(days_from("1"), Ok(Some(1)));
        for wrong in ["0", "-3", "4000", "a month", "1.5"] {
            assert!(days_from(wrong).is_err(), "{wrong}");
        }
    }
}
