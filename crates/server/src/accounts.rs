//! Who is calling, and who they may act as.
//!
//! A request comes with a secret. The server never keeps a secret, only its
//! SHA-256 digest: someone who reads the database cannot act as anyone.
//! The secrets are 32 random bytes from the operating system, so a fast
//! digest is enough; there is no password to guess.
//!
//! Two kinds of credential exist (decision 0006):
//!
//! - a **session**, which a person gets by signing in themselves. It acts
//!   as that person;
//! - a **token**, which a session creates for the `tramed` binary. It acts as
//!   a tool of that person: what it writes comes from an agent, under the
//!   name the agent declares, or from that person working by hand.
//!
//! [`acting`] is the rule that turns what a client declares into who the
//! server records. A client never chooses which person it is.

use sha2::{Digest as _, Sha256};
use tramed_api::account::CredentialKind;
use tramed_api::{Problem, Refusal};
use tramed_core::{Actor, ActorKind, StoreError};

/// How many minutes a sign-in code can be used after it was sent.
pub const CODE_MINUTES: u64 = 15;

/// How many sign-in codes may wait, unused and not yet too old, for one
/// address. Asking for one more is refused: the server sends email to
/// whatever address it is given, and must not be made to flood one.
pub const MAX_WAITING_CODES: usize = 5;

/// How many days a session lasts. A token does not expire; it is revoked.
pub const SESSION_DAYS: u64 = 30;

/// A person with an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The account's number.
    pub id: u64,
    /// The name their work is recorded under.
    pub name: String,
    /// Their email address, in lower case.
    pub email: String,
}

impl From<&Person> for tramed_api::account::Person {
    fn from(person: &Person) -> Self {
        Self {
            id: person.id,
            name: person.name.clone(),
            email: person.email.clone(),
        }
    }
}

/// Who sent a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// A person, signed in themselves.
    Session(Person),
    /// A tool acting for a person.
    Token(Person),
    /// A caller whose declarations are believed, as the local store believes
    /// its own. No credential kept in the database gives this: it exists so
    /// that the store's rules can be tested through the API with the actors
    /// the cases name.
    Trusted,
}

impl Caller {
    /// The person behind the credential, and its kind.
    pub fn person(&self) -> Option<(&Person, CredentialKind)> {
        match self {
            Self::Session(person) => Some((person, CredentialKind::Session)),
            Self::Token(person) => Some((person, CredentialKind::Token)),
            Self::Trusted => None,
        }
    }
}

/// The actor the server records when `caller` declares it acts as
/// `declared`.
///
/// - A session is its person, whatever name was declared. It cannot write
///   as an agent.
/// - A token writes as the agent or integration it declares. When it
///   declares a person, that is work done by hand, and it is recorded
///   under the name of the token's person, not the declared one.
pub fn acting(caller: &Caller, declared: Actor) -> Result<Actor, Refusal> {
    match caller {
        Caller::Trusted => Ok(declared),
        Caller::Session(person) => match declared.kind() {
            ActorKind::Person => in_person(person),
            ActorKind::Agent | ActorKind::Integration => Err(Refusal::new(
                Problem::NotAllowed,
                "a person signed in themselves acts as that person, not as an agent or a tool",
            )),
        },
        Caller::Token(person) => match declared.kind() {
            ActorKind::Person => in_person(person),
            ActorKind::Agent | ActorKind::Integration => Ok(declared),
        },
    }
}

/// The person who may do `action`, which is reserved to someone signed in
/// themselves: a token is refused, whatever it declares.
pub fn in_session(caller: &Caller, declared: Actor, action: &str) -> Result<Actor, Refusal> {
    match caller {
        Caller::Trusted => Ok(declared),
        Caller::Session(person) => in_person(person),
        Caller::Token(_) => Err(Refusal::new(
            Problem::NeedsSession {
                action: action.to_owned(),
            },
            format!("only a person signed in themselves can {action}; a token cannot"),
        )),
    }
}

fn in_person(person: &Person) -> Result<Actor, Refusal> {
    Actor::person(person.name.as_str())
        .map_err(|e| Refusal::from(&StoreError::Corrupt(e.to_string())))
}

/// The SHA-256 digest of a secret: what the server keeps and looks up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Digest(Vec<u8>);

impl Digest {
    /// The digest of `secret`.
    pub fn of(secret: &str) -> Self {
        Self(Sha256::digest(secret.as_bytes()).to_vec())
    }

    /// The 32 bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// What a secret is for. It is written at its start, so that a secret found
/// in a file or a log can be recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Sent by email to sign in. Used once.
    SignInCode,
    /// A person's session.
    Session,
    /// A token for the `tramed` binary.
    Token,
}

/// A new secret: 32 bytes from the operating system, in hexadecimal.
pub fn new_secret(purpose: Purpose) -> Result<String, StoreError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| StoreError::Backend(format!("no random bytes available: {e}").into()))?;
    let mut secret = String::from(match purpose {
        Purpose::SignInCode => "tramed_code_",
        Purpose::Session => "tramed_session_",
        Purpose::Token => "tramed_token_",
    });
    for byte in bytes {
        secret.push_str(&format!("{byte:02x}"));
    }
    Ok(secret)
}

/// An email address as accounts are keyed by it: trimmed, in lower case.
/// `None` when it cannot be an address. Whether it is a real one is shown
/// by the person receiving the code.
pub fn email_address(given: &str) -> Option<String> {
    let email = given.trim().to_lowercase();
    let (local, domain) = email.split_once('@')?;
    let plausible = !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && email.len() <= 254
        && !email.chars().any(|c| c.is_whitespace() || c.is_control());
    plausible.then_some(email)
}

/// The name a new account starts with: what stands before the `@`.
pub fn first_name_for(email: &str) -> &str {
    email.split_once('@').map_or(email, |(local, _)| local)
}

/// Where the server keeps accounts and credentials. It only ever sees
/// digests.
pub trait Accounts: Send + Sync + 'static {
    /// Remembers that `code` signs `email` in, for a short time. `false`,
    /// and nothing kept, when [`MAX_WAITING_CODES`] codes already wait for
    /// that address.
    fn keep_sign_in_code(&self, email: &str, code: &Digest) -> Result<bool, StoreError>;

    /// Uses up `code`. When it was valid, opens `session` for the person it
    /// was sent to, whose account is created on first sign-in, and returns
    /// them. `None` when the code is unknown, already used or too old.
    fn redeem_sign_in_code(
        &self,
        code: &Digest,
        session: &Digest,
    ) -> Result<Option<Person>, StoreError>;

    /// Adds a token that acts for `person`.
    fn add_token(&self, person: u64, label: &str, token: &Digest) -> Result<(), StoreError>;

    /// Who holds this credential. `None` when it is unknown, expired or
    /// revoked.
    fn caller(&self, credential: &Digest) -> Result<Option<Caller>, StoreError>;

    /// Makes the credential useless from now on.
    fn revoke(&self, credential: &Digest) -> Result<(), StoreError>;
}

/// How a sign-in code reaches a person.
pub trait Mailer: Send + Sync + 'static {
    /// Sends `code` to `email`.
    fn send_sign_in_code(&self, email: &str, code: &str) -> Result<(), StoreError>;
}

/// Writes sign-in codes to the server's log instead of sending them.
/// **For development only**: whoever reads the log can sign in as anyone.
pub struct LogMailer;

impl Mailer for LogMailer {
    fn send_sign_in_code(&self, email: &str, code: &str) -> Result<(), StoreError> {
        eprintln!("tramed-server: sign-in code for {email}: {code}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn ada() -> Person {
        Person {
            id: 1,
            name: "ada".into(),
            email: "ada@example.org".into(),
        }
    }

    #[test]
    fn a_session_is_its_person_whatever_name_it_declares() -> TestResult {
        let caller = Caller::Session(ada());
        assert_eq!(
            acting(&caller, Actor::person("Somebody Else")?),
            Ok(Actor::person("ada")?)
        );
        Ok(())
    }

    #[test]
    fn a_session_cannot_write_as_an_agent_or_a_tool() -> TestResult {
        let caller = Caller::Session(ada());
        for declared in [Actor::agent("claude")?, Actor::integration("ci")?] {
            let refused = acting(&caller, declared).err().map(|r| r.error);
            assert_eq!(refused, Some(Problem::NotAllowed));
        }
        Ok(())
    }

    #[test]
    fn a_token_writes_as_the_agent_it_declares() -> TestResult {
        let caller = Caller::Token(ada());
        assert_eq!(
            acting(&caller, Actor::agent("claude")?),
            Ok(Actor::agent("claude")?)
        );
        assert_eq!(
            acting(&caller, Actor::integration("ci")?),
            Ok(Actor::integration("ci")?)
        );
        Ok(())
    }

    #[test]
    fn a_token_cannot_choose_which_person_it_is() -> TestResult {
        let caller = Caller::Token(ada());
        assert_eq!(
            acting(&caller, Actor::person("Grace")?),
            Ok(Actor::person("ada")?)
        );
        Ok(())
    }

    #[test]
    fn what_needs_a_session_is_refused_to_a_token_whatever_it_declares() -> TestResult {
        let caller = Caller::Token(ada());
        for declared in [Actor::person("ada")?, Actor::agent("claude")?] {
            let refused = in_session(&caller, declared, "approve an intent");
            assert_eq!(
                refused.err().map(|r| r.error),
                Some(Problem::NeedsSession {
                    action: "approve an intent".into()
                })
            );
        }
        assert_eq!(
            in_session(
                &Caller::Session(ada()),
                Actor::person("x")?,
                "approve an intent"
            ),
            Ok(Actor::person("ada")?)
        );
        Ok(())
    }

    #[test]
    fn a_trusted_caller_is_believed() -> TestResult {
        let declared = Actor::person("Grace")?;
        assert_eq!(acting(&Caller::Trusted, declared.clone()), Ok(declared));
        Ok(())
    }

    #[test]
    fn secrets_are_long_different_and_say_what_they_are() -> TestResult {
        let (first, second) = (new_secret(Purpose::Token)?, new_secret(Purpose::Token)?);
        assert_ne!(first, second);
        assert!(first.starts_with("tramed_token_"));
        assert_eq!(first.len(), "tramed_token_".len() + 64);
        assert!(new_secret(Purpose::Session)?.starts_with("tramed_session_"));
        assert!(new_secret(Purpose::SignInCode)?.starts_with("tramed_code_"));
        Ok(())
    }

    #[test]
    fn a_digest_is_sha_256_and_does_not_contain_the_secret() {
        // The published test vector for "abc".
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let hex: String = Digest::of("abc")
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, expected);
        assert_ne!(Digest::of("abc"), Digest::of("abd"));
    }

    #[test]
    fn email_addresses_are_trimmed_and_lowered_and_nonsense_is_refused() {
        assert_eq!(
            email_address("  Ada@Example.ORG "),
            Some("ada@example.org".to_owned())
        );
        for nonsense in [
            "",
            "ada",
            "@example.org",
            "ada@",
            "ada@example",
            "a da@example.org",
            "ada@@example.org",
            "ada@.org",
            "ada@example.",
        ] {
            assert_eq!(email_address(nonsense), None, "{nonsense}");
        }
        assert_eq!(first_name_for("ada@example.org"), "ada");
    }
}
