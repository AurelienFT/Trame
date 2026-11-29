//! Proof levels. Internal codes (T0..T4) stay internal; the UI uses
//! [`Level::label`].

/// How strongly a criterion is backed. Ordered from weakest to strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The author says it is done.
    T0,
    /// Justified by code cited at a pinned commit.
    T1,
    /// A retained test or execution demonstrates it.
    T2,
    /// A second actor reproduces it end to end.
    T3,
    /// For a bug: the fix is proven under the failing conditions.
    T4,
}

impl Level {
    /// Every level, weakest first.
    pub const ALL: [Self; 5] = [Self::T0, Self::T1, Self::T2, Self::T3, Self::T4];

    /// The plain word shown to users.
    pub fn label(self) -> &'static str {
        match self {
            Self::T0 => "Claimed",
            Self::T1 => "Explained",
            Self::T2 => "Tested",
            Self::T3 => "Double-checked",
            Self::T4 => "Fix confirmed",
        }
    }

    /// The internal code, for storage and logs. Never show it to users.
    pub fn code(self) -> &'static str {
        match self {
            Self::T0 => "T0",
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
            Self::T4 => "T4",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_the_vocabulary_table() {
        let labels: Vec<_> = Level::ALL.iter().map(|l| l.label()).collect();
        assert_eq!(
            labels,
            [
                "Claimed",
                "Explained",
                "Tested",
                "Double-checked",
                "Fix confirmed"
            ]
        );
    }

    #[test]
    fn labels_never_contain_internal_codes() {
        for l in Level::ALL {
            assert!(!l.label().contains(l.code()), "{l:?}");
        }
    }

    #[test]
    fn levels_are_ordered_weakest_first() {
        assert!(Level::ALL.windows(2).all(|w| w[0] < w[1]));
    }
}
