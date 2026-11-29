//! Opaque identifiers. Storage allocates them; the domain only compares them.

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            /// Wraps a raw identifier.
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            /// The raw identifier.
            pub const fn get(self) -> u64 {
                self.0
            }
        }
    };
}

id_type!(
    /// Identifies a [`crate::Signal`].
    SignalId
);
id_type!(
    /// Identifies an [`crate::Intent`].
    IntentId
);
id_type!(
    /// Identifies a [`crate::Criterion`] within the whole project.
    CriterionId
);
id_type!(
    /// Identifies a [`crate::Plan`].
    PlanId
);
id_type!(
    /// Identifies a [`crate::Step`] of a plan.
    StepId
);
id_type!(
    /// Identifies a [`crate::Run`].
    RunId
);
id_type!(
    /// Identifies a [`crate::Proof`].
    ProofId
);
id_type!(
    /// Identifies a [`crate::Decision`].
    DecisionId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_round_trips_its_raw_value() {
        assert_eq!(IntentId::new(42).get(), 42);
        assert_eq!(StepId::new(7), StepId::new(7));
        assert_ne!(StepId::new(7), StepId::new(8));
    }
}
