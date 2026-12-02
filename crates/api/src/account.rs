//! Signing in, and what a signed-in caller learns about itself.
//!
//! A person signs in with a code sent to their email address and gets a
//! *session*. A session can create *tokens*, which the `tramed` binary keeps
//! and which act as a tool of that person. Both are sent as
//! `Authorization: Bearer <secret>`.

use serde::{Deserialize, Serialize};

/// Asks for a sign-in code to be sent to an email address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSignIn {
    /// The address to send the code to.
    pub email: String,
}

/// Exchanges a sign-in code for a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinishSignIn {
    /// The code that was sent.
    pub code: String,
    /// Asked by a browser: keep the session in a cookie the page's code
    /// cannot read, and do not answer with its secret. The answer is then
    /// a [`SignedInBrowser`].
    #[serde(default)]
    pub cookie: bool,
}

/// A person with an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// The account's number.
    pub id: u64,
    /// The name their work is recorded under.
    pub name: String,
    /// Their email address.
    pub email: String,
}

/// A new session. The secret is shown this once and cannot be read again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    /// What to send as the bearer credential.
    pub secret: String,
    /// Who signed in.
    pub person: Person,
}

/// A new session kept in a cookie. Its secret is not in the answer: no
/// code running in the page ever holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedInBrowser {
    /// Who signed in.
    pub person: Person,
}

/// Asks for a token, from a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewToken {
    /// What the token is for, in the person's words: "work laptop".
    pub label: String,
}

/// A new token. The secret is shown this once and cannot be read again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedToken {
    /// What to send as the bearer credential.
    pub secret: String,
}

/// The kind of credential a request came with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// A person signed in themselves.
    Session,
    /// A tool acting for a person.
    Token,
}

/// Who the server takes the caller for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    /// The person signed in, or the person the token acts for.
    pub person: Person,
    /// The kind of credential the request came with.
    pub signed_in_with: CredentialKind,
}
