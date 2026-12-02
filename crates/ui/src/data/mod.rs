//! The data-access seam.
//!
//! Screens read one [`Snapshot`] of a project through a [`ProjectClient`].
//! Both are defined in `tramed-core`, with every fact the screens show, so
//! that the app, the CLI and the server share one definition.
//!
//! A real project comes from the Tramed server ([`server`]). The sample
//! dataset ([`sample::SampleClient`]) stays, for working on the screens and
//! for looking at the app without an account.

pub mod sample;
pub mod server;

pub use tramed_core::snapshot::{
    Activity, Assumption, Channel, ClientError, DecisionEntry, Delivery, IntentEntry, Origin,
    Project, ProjectClient, Proposal, ProposalKind, RunEntry, RunState, SignalEntry, Snapshot,
    Zone,
};
