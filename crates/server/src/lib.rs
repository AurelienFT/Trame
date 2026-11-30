//! Trame's hosted server (decision 0006).
//!
//! - [`http`]: the API the `trame` binary and the web app call.
//! - [`postgres`]: the store the server keeps every project in.
//!
//! Nothing here calls a model or starts an agent (decision 0004).

pub mod http;
pub mod postgres;
