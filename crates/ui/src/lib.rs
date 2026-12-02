//! The Tramed app, one Dioxus codebase for web, desktop and mobile.
//!
//! - [`data`] is the seam to the project's data: the Tramed server for a
//!   real project, and an in-memory sample built with the real
//!   `tramed-core` types.
//! - [`view`] turns that data into what each screen shows. It is plain Rust
//!   and holds the tests.
//! - [`components`] and [`screens`] are layout only.
//! - [`app`] holds the routes and the shell.
//!
//! The app never calls a model and never starts an agent (decision 0004):
//! where the mockups ask for an agent, it prepares a prompt for the person
//! to run in their own Claude Code.

pub mod app;
pub mod components;
pub mod data;
pub mod screens;
pub mod view;

pub use app::App;
