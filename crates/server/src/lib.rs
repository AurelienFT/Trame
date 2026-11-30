//! Trame's hosted server (decision 0006).
//!
//! For now this crate holds one thing: [`postgres`], the store the server
//! keeps every project in. The HTTP API comes on top of it.
//!
//! Nothing here calls a model or starts an agent (decision 0004).

pub mod postgres;
