//! The data-access seam.
//!
//! Screens read one [`Snapshot`] of a project through a [`ProjectClient`].
//! Both are defined in `trame-core`, with every fact the screens show, so
//! that the app, the CLI and the server share one definition. Today the only
//! client is [`sample::SampleClient`], an in-memory dataset. A client that
//! talks to the Trame server replaces it later without touching the screens.

pub mod sample;

pub use trame_core::snapshot::{
    Activity, Assumption, Channel, ClientError, DecisionEntry, Delivery, IntentEntry, Origin,
    Project, ProjectClient, Proposal, ProposalKind, RunEntry, RunState, SignalEntry, Snapshot,
    Zone,
};
