//! Sign-in codes sent by email, over SMTP.
//!
//! SMTP is what every mail provider speaks: the operator configures a URL
//! and a sender address, and can change provider without a change here.
//!
//! The code is a secret for fifteen minutes. It goes into the message and
//! nowhere else: not into a log, not into an error.
//!
//! The message carries the code twice: in a link to the app's sign-in
//! page, to click, and alone, to paste where it was asked for (in the
//! terminal for `tramed login`, or in another browser). In the link it
//! stands after `#`, which a browser never sends to a server: it does not
//! reach the access log of the proxy in front of the app.

use std::time::Duration;

use lettre::message::{Mailbox, MultiPart};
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
    /// The app's address, where the link in the message leads, is not one
    /// a person's browser can open safely.
    App(String),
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
            Self::App(why) => write!(
                f,
                "TRAMED_APP_URL is not the app's address ({why}). It looks like \
                 https://tramed.example.org"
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

/// The app's sign-in page, from the address the operator gave for the app.
///
/// The address goes into every message, so it is checked here: HTTPS,
/// unless the app is on this machine; nothing after the host and path; and
/// none of the characters that would need escaping in the message.
fn sign_in_page(app: &str) -> Result<String, BadEmailSetup> {
    let app = app.trim().trim_end_matches('/');
    let rest = if let Some(rest) = app.strip_prefix("https://") {
        rest
    } else if let Some(rest) = app.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or(rest);
        let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
        if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
            return Err(BadEmailSetup::App(
                "it must start with https://, unless the app is on this machine".to_owned(),
            ));
        }
        rest
    } else {
        return Err(BadEmailSetup::App("it must start with https://".to_owned()));
    };
    if rest.split('/').next().is_none_or(str::is_empty) {
        return Err(BadEmailSetup::App("it has no host".to_owned()));
    }
    if let Some(bad) = rest
        .chars()
        .find(|c| c.is_whitespace() || c.is_control() || "?#&\"'<>@\\".contains(*c))
    {
        return Err(BadEmailSetup::App(format!(
            "`{bad}` cannot be in it: give the address of the page the app starts on"
        )));
    }
    Ok(format!("{app}/login"))
}

/// Sends sign-in codes through an SMTP server.
pub struct SmtpMailer {
    transport: SmtpTransport,
    from: Mailbox,
    /// The app's sign-in page, where the link in the message leads.
    sign_in_page: String,
}

impl SmtpMailer {
    /// A mailer that sends through the server at `url`
    /// (`smtps://user:password@host`, or `smtp://…?tls=required`), from
    /// `from` (`Tramed <sign-in@example.org>`), with a link to the app at
    /// `app` (`https://tramed.example.org`).
    ///
    /// Nothing is sent or connected here: a wrong password shows when the
    /// first code is asked for.
    pub fn new(url: &str, from: &str, app: &str) -> Result<Self, BadEmailSetup> {
        let sign_in_page = sign_in_page(app)?;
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
        Ok(Self {
            transport,
            from,
            sign_in_page,
        })
    }
}

/// The message that carries a code: a button to click, and the code alone
/// to paste. In HTML, with the same words in plain text for a mail reader
/// that shows no HTML.
///
/// Every character is ASCII and no line is long, so the message travels as
/// it is written: the code and the link are never cut or encoded.
fn message(
    from: &Mailbox,
    to: &str,
    code: &str,
    sign_in_page: &str,
) -> Result<Message, StoreError> {
    let to: Mailbox = to
        .parse()
        .map_err(|_| StoreError::Backend("the address cannot receive email".into()))?;
    // The page and the code hold no character to escape in HTML: the page
    // was checked by `sign_in_page`, the code is hexadecimal.
    let link = format!("{sign_in_page}#code={code}");
    let text = format!(
        "Open this link to sign in to Tramed:\n\
         \n\
         {link}\n\
         \n\
         Or paste this code where you asked for it:\n\
         \n\
         {code}\n\
         \n\
         It works once, for {CODE_MINUTES} minutes.\n\
         \n\
         If you did not ask to sign in, ignore this message: without it, nobody gets in.\n"
    );
    let html = format!(
        "<!DOCTYPE html>\n\
         <html><body style=\"font-family: sans-serif; color: #1c1c1c;\">\n\
         <p>Sign in to Tramed:</p>\n\
         <p><a href=\"{link}\"\n\
         style=\"display: inline-block; padding: 10px 18px; border-radius: 6px;\n\
         background: #1c1c1c; color: #ffffff; text-decoration: none;\">Sign in to Tramed</a></p>\n\
         <p>Or paste this code where you asked for it:</p>\n\
         <p style=\"font-family: monospace;\">\n\
         {code}\n\
         </p>\n\
         <p>It works once, for {CODE_MINUTES} minutes.</p>\n\
         <p style=\"color: #6b6b6b;\">If you did not ask to sign in, ignore this message:\n\
         without it, nobody gets in.</p>\n\
         </body></html>\n"
    );
    Message::builder()
        .from(from.clone())
        .to(to)
        .subject("Your Tramed sign-in code")
        .multipart(MultiPart::alternative_plain_html(text, html))
        .map_err(|_| StoreError::Backend("the sign-in email could not be written".into()))
}

impl Mailer for SmtpMailer {
    fn send_sign_in_code(&self, email: &str, code: &str) -> Result<(), StoreError> {
        let message = message(&self.from, email, code, &self.sign_in_page)?;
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
        let unencrypted = SmtpMailer::new(
            "smtp://user:hunter2@smtp.example.org",
            "a@b.org",
            "https://tramed.example.org",
        );
        assert_eq!(unencrypted.err(), Some(BadEmailSetup::NotEncrypted));

        let Err(unreadable) = SmtpMailer::new(
            "smtps://user:hunter2@",
            "a@b.org",
            "https://tramed.example.org",
        ) else {
            panic!("an address without a host was accepted");
        };
        assert!(!unreadable.to_string().contains("hunter2"), "{unreadable}");

        let Err(sender) = SmtpMailer::new(
            "smtps://smtp.example.org",
            "not an address",
            "https://tramed.example.org",
        ) else {
            panic!("a sender that is not an address was accepted");
        };
        assert!(
            sender.to_string().starts_with("TRAMED_EMAIL_FROM"),
            "{sender}"
        );
        assert!(
            SmtpMailer::new(
                "smtps://u:p@smtp.example.org",
                "Tramed <in@example.org>",
                "https://tramed.example.org"
            )
            .is_ok()
        );
    }

    /// A message as a mail reader shows it: quoted-printable undone.
    fn as_read(message: &Message) -> String {
        String::from_utf8_lossy(&message.formatted())
            .replace("=\r\n", "")
            .replace("=3D", "=")
    }

    #[test]
    fn the_message_has_a_link_to_click_and_the_code_to_paste() -> Result<(), StoreError> {
        let from: Mailbox = "Tramed <sign-in@example.org>"
            .parse()
            .map_err(|_| StoreError::Backend("bad test sender".into()))?;
        let code = format!("tramed_code_{}", "ab".repeat(32));
        let message = message(
            &from,
            "ada@example.org",
            &code,
            "https://tramed.example.org/login",
        )?;
        let text = as_read(&message);
        assert!(text.contains("To: ada@example.org"), "{text}");
        assert!(
            text.contains("From: Tramed <sign-in@example.org>"),
            "{text}"
        );
        assert!(text.contains("Subject: Your Tramed sign-in code"), "{text}");
        assert!(text.contains("multipart/alternative"), "{text}");

        let link = format!("https://tramed.example.org/login#code={code}");
        // In the plain text, and as the button's target in the HTML.
        assert!(text.contains(&format!("\r\n{link}\r\n")), "{text}");
        assert!(text.contains(&format!("<a href=\"{link}\"")), "{text}");
        // The code alone on its line, in both, for a reader that pastes it.
        assert_eq!(
            text.lines().filter(|line| *line == code).count(),
            2,
            "{text}"
        );
        assert!(text.contains("It works once, for 15 minutes."), "{text}");
        Ok(())
    }

    #[test]
    fn the_link_leads_to_the_app_only_over_https_unless_the_app_is_on_this_machine() {
        assert_eq!(
            sign_in_page("https://tramed.example.org"),
            Ok("https://tramed.example.org/login".to_owned())
        );
        assert_eq!(
            sign_in_page(" https://tramed.example.org/ "),
            Ok("https://tramed.example.org/login".to_owned())
        );
        assert_eq!(
            sign_in_page("https://example.org/tramed"),
            Ok("https://example.org/tramed/login".to_owned())
        );
        assert_eq!(
            sign_in_page("http://localhost:4000"),
            Ok("http://localhost:4000/login".to_owned())
        );
        assert_eq!(
            sign_in_page("http://127.0.0.1:4000"),
            Ok("http://127.0.0.1:4000/login".to_owned())
        );
        for app in [
            "http://tramed.example.org",
            "http://localhost.example.org",
            "tramed.example.org",
            "https://",
            "https:///login",
            "https://tramed.example.org/?next=x",
            "https://tramed.example.org/#x",
            "https://tramed.example.org/\"><script>",
            "https://user@tramed.example.org",
            "https://tramed example.org",
        ] {
            let refused = sign_in_page(app);
            assert!(
                matches!(refused, Err(BadEmailSetup::App(_))),
                "{app}: {refused:?}"
            );
        }
        let Err(said) =
            SmtpMailer::new("smtps://smtp.example.org", "a@b.org", "tramed.example.org")
        else {
            panic!("an app without https:// was accepted");
        };
        assert!(said.to_string().starts_with("TRAMED_APP_URL"), "{said}");
    }
}
