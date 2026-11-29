//! Verdicts on a criterion. Internal names stay internal; the UI uses
//! [`Verdict::label`].

/// The state of the reasoning behind a criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The reasoning held up when challenged. Not a formal proof.
    Established,
    /// Work remains.
    Owed,
    /// The reasoning misses a case; no failing case is confirmed.
    Invalid,
    /// A failing case is confirmed.
    Broken,
}

impl Verdict {
    /// Every verdict.
    pub const ALL: [Self; 4] = [Self::Established, Self::Owed, Self::Invalid, Self::Broken];

    /// The plain word shown to users.
    pub fn label(self) -> &'static str {
        match self {
            Self::Established => "Done",
            Self::Owed => "To do",
            Self::Invalid => "Gap found",
            Self::Broken => "Broken",
        }
    }

    /// The internal code, for storage and logs. Never show it to users.
    pub fn code(self) -> &'static str {
        match self {
            Self::Established => "established",
            Self::Owed => "owed",
            Self::Invalid => "invalid",
            Self::Broken => "broken",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_the_vocabulary_table() {
        let labels: Vec<_> = Verdict::ALL.iter().map(|v| v.label()).collect();
        assert_eq!(labels, ["Done", "To do", "Gap found", "Broken"]);
    }

    #[test]
    fn labels_never_contain_internal_codes() {
        // "broken" is both the code and the plain word, by design.
        for v in Verdict::ALL.into_iter().filter(|v| *v != Verdict::Broken) {
            assert!(!v.label().to_lowercase().contains(v.code()), "{v:?}");
        }
    }
}
