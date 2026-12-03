//! Tramed's hosted server (decision 0006).
//!
//! - [`accounts`]: who is calling, and who they may act as.
//! - [`organisations`]: who may reach which project.
//! - [`http`]: the API the `tramed` binary and the web app call.
//! - [`postgres`]: the store the server keeps every project in.
//!
//! Nothing here calls a model or starts an agent (decision 0004).

pub mod accounts;
pub mod changes;
pub mod email;
pub mod http;
pub mod organisations;
pub mod postgres;
#[cfg(feature = "testing")]
pub mod testing;
