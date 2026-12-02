//! Sign-in codes sent by email, over SMTP.
//!
//! SMTP is what every mail provider speaks: the operator configures a URL
//! and a sender address, and can change provider without a change here.
//!
//! The code is a secret for fifteen minutes. It goes into the message and
//! nowhere else: not into a log, not into an error.

use std::time::Duration;

use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::{Message, SmtpTransport, Transport};
use tramed_core::StoreError;

use crate::accounts::{CODE_MINUTES, Mailer};

/// How long the server waits for the mail provider before giving up. The
/// person is waiting for the page to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why the email configuration was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadEmailSetup {
    /// The URL is not one of an SMTP server.
    Url(String),
    /// The connection would not be encrypted, to a server that is not on
    /// this machine: the provider's password and the codes would travel in
    /// the clear.
    NotEncrypted,
    /// The sender is not an email address.
    Sender(String),
}

impl std::fmt::Display for BadEmailSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Url(why) => write!(
                f,
                "TRAMED_SMTP_URL is not the address of an SMTP server ({why}). It looks like \
                 smtps://user:password@smtp.example.org"
            ),
            Self::NotEncrypted => write!(
                f,
                "TRAMED_SMTP_URL would send the password and the sign-in codes without \
                 encryption. Use smtps://…, or smtp://…?tls=required"
            ),
            Self::Sender(why) => write!(
                f,
                "TRAMED_EMAIL_FROM is not an email address ({why}). It looks like \
                 Tramed <sign-in@example.org>"
            ),
        }
    }
}

impl std::error::Error for BadEmailSetup {}

/// Whether a connection to `url` is encrypted, or stays on this machine.
fn safe(url: &str) -> bool {
    let encrypted =
        url.starts_with("smtps://") || (url.starts_with("smtp://") && url.contains("tls=required"));
    // What follows the last `@` before the path is the host.
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    encrypted || matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Sends sign-in codes through an SMTP server.
pub struct SmtpMailer {
    transport: SmtpTransport,
    from: Mailbox,
}

impl SmtpMailer {
    /// A mailer that sends through the server at `url`
    /// (`smtps://user:password@host`, or `smtp://…?tls=required`), from
    /// `from` (`Tramed <sign-in@example.org>`).
    ///
    /// Nothing is sent or connected here: a wrong password shows when the
    /// first code is asked for.
    pub fn new(url: &str, from: &str) -> Result<Self, BadEmailSetup> {
        if !safe(url) {
            return Err(BadEmailSetup::NotEncrypted);
        }
        let transport = SmtpTransport::from_url(url)
            // The error may quote the URL, which holds the password.
            .map_err(|_| BadEmailSetup::Url("it could not be read".to_owned()))?
            .timeout(Some(PATIENCE))
            .build();
        let from = from
            .parse()
            .map_err(|e: lettre::address::AddressError| BadEmailSetup::Sender(e.to_string()))?;
        Ok(Self { transport, from })
    }
}

/// The message that carries a code. In plain text: a code is copied, not
/// clicked, and a plain message has nothing in it to distrust.
fn message(from: &Mailbox, to: &str, code: &str) -> Result<Message, StoreError> {
    let to: Mailbox = to
        .parse()
        .map_err(|_| StoreError::Backend("the address cannot receive email".into()))?;
    Message::builder()
        .from(from.clone())
        .to(to)
        .subject("Your Tramed sign-in code")
        .header(ContentType::TEXT_PLAIN)
        .body(format!(
            "Here is your code to sign in to Tramed:\n\
             \n\
             {code}\n\
             \n\
             Paste it where you asked for it. It works once, for {CODE_MINUTES} minutes.\n\
             \n\
             If you did not ask to sign in, ignore this message: without this code, nobody \
             gets in.\n"
        ))
        .map_err(|_| StoreError::Backend("the sign-in email could not be written".into()))
}

impl Mailer for SmtpMailer {
    fn send_sign_in_code(&self, email: &str, code: &str) -> Result<(), StoreError> {
        let message = message(&self.from, email, code)?;
        self.transport
            .send(&message)
            .map(drop)
            // The provider's answer is kept for the server's log. It does
            // not hold the code.
            .map_err(|e| StoreError::Backend(format!("the sign-in email was not sent: {e}").into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_must_be_encrypted_unless_it_stays_on_this_machine() {
        for url in [
            "smtps://user:secret@smtp.example.org",
            "smtps://smtp.example.org:465",
            "smtp://user:secret@smtp.example.org:587?tls=required",
            "smtp://127.0.0.1:1025",
            "smtp://localhost:1025",
            "smtp://user:p@localhost",
        ] {
            assert!(safe(url), "{url}");
        }
        for url in [
            "smtp://user:secret@smtp.example.org",
            "smtp://smtp.example.org:25",
            "smtp://user:secret@smtp.example.org:587?tls=opportunistic",
            // A host that only starts like this machine's name.
            "smtp://localhost.example.org",
            // This machine's name in the password does not make it local.
            "smtp://user:localhost@smtp.example.org",
        ] {
            assert!(!safe(url), "{url}");
        }
    }

    #[test]
    fn a_bad_setup_is_refused_in_words_that_do_not_repeat_the_password() {
        let unencrypted = SmtpMailer::new("smtp://user:hunter2@smtp.example.org", "a@b.org");
        assert_eq!(unencrypted.err(), Some(BadEmailSetup::NotEncrypted));

        let Err(unreadable) = SmtpMailer::new("smtps://user:hunter2@", "a@b.org") else {
            panic!("an address without a host was accepted");
        };
        assert!(!unreadable.to_string().contains("hunter2"), "{unreadable}");

        let Err(sender) = SmtpMailer::new("smtps://smtp.example.org", "not an address") else {
            panic!("a sender that is not an address was accepted");
        };
        assert!(
            sender.to_string().starts_with("TRAMED_EMAIL_FROM"),
            "{sender}"
        );
        assert!(SmtpMailer::new("smtps://u:p@smtp.example.org", "Tramed <in@example.org>").is_ok());
    }

    #[test]
    fn the_message_carries_the_code_and_says_what_to_do_with_it() -> Result<(), StoreError> {
        let from: Mailbox = "Tramed <sign-in@example.org>"
            .parse()
            .map_err(|_| StoreError::Backend("bad test sender".into()))?;
        let message = message(&from, "ada@example.org", "tramed_code_abc123")?;
        let text = String::from_utf8_lossy(&message.formatted()).into_owned();
        assert!(text.contains("To: ada@example.org"), "{text}");
        assert!(
            text.contains("From: Tramed <sign-in@example.org>"),
            "{text}"
        );
        assert!(text.contains("Subject: Your Tramed sign-in code"), "{text}");
        assert!(text.contains("tramed_code_abc123"), "{text}");
        assert!(text.contains("It works once, for 15 minutes."), "{text}");
        Ok(())
    }
}
