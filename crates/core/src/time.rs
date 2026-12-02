//! When something was recorded.
//!
//! A proof is a dated fact (decision 0007): it stays true and it gets old.
//! The date is set by the store that records the proof, never by its author.

/// A moment, to the second: seconds since 1970-01-01 00:00:00 UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(u64);

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

impl Moment {
    /// The moment that many seconds after the start of 1970, UTC.
    pub const fn from_unix_seconds(seconds: u64) -> Self {
        Self(seconds)
    }

    /// Seconds since the start of 1970, UTC.
    pub const fn unix_seconds(self) -> u64 {
        self.0
    }

    /// The current moment, by this machine's clock.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn now() -> Self {
        let since_1970 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        // A clock set before 1970 is a broken clock; every age then reads
        // "just now" instead of failing the command.
        Self(since_1970.map_or(0, |d| d.as_secs()))
    }

    /// How long before `now` this moment was, in plain words: `just now`,
    /// `5 min ago`, `3 h ago`, `12 days ago`.
    ///
    /// Two machines' clocks never agree exactly. A moment that reads as
    /// later than `now` is shown as `just now`, not as an error.
    pub fn ago(self, now: Self) -> String {
        let seconds = now.0.saturating_sub(self.0);
        if seconds < MINUTE {
            "just now".to_owned()
        } else if seconds < HOUR {
            format!("{} min ago", seconds / MINUTE)
        } else if seconds < 2 * DAY {
            format!("{} h ago", seconds / HOUR)
        } else {
            format!("{} days ago", seconds / DAY)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(seconds: u64) -> String {
        let then = Moment::from_unix_seconds(1_800_000_000);
        then.ago(Moment::from_unix_seconds(then.unix_seconds() + seconds))
    }

    #[test]
    fn an_age_is_said_in_the_largest_unit_that_fits() {
        assert_eq!(after(0), "just now");
        assert_eq!(after(59), "just now");
        assert_eq!(after(60), "1 min ago");
        assert_eq!(after(59 * MINUTE + 59), "59 min ago");
        assert_eq!(after(HOUR), "1 h ago");
        assert_eq!(after(47 * HOUR + 59 * MINUTE), "47 h ago");
        assert_eq!(after(2 * DAY), "2 days ago");
        assert_eq!(after(400 * DAY), "400 days ago");
    }

    #[test]
    fn a_moment_later_than_now_reads_as_just_now() {
        let now = Moment::from_unix_seconds(1_800_000_000);
        let ahead = Moment::from_unix_seconds(now.unix_seconds() + 90);
        assert_eq!(ahead.ago(now), "just now");
    }

    #[test]
    fn now_is_after_this_code_was_written() {
        // 2026-01-01.
        assert!(Moment::now() > Moment::from_unix_seconds(1_767_225_600));
    }
}
