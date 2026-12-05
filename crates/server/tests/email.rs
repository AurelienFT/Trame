//! Sign-in codes sent by email, and the limit on how many wait for one
//! address.
//!
//! The mail provider here is a small SMTP server on this machine that keeps
//! what it receives. It speaks the real protocol; it does not encrypt, which
//! the server only accepts for a provider on the same machine.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tramed_server::email::SmtpMailer;
use tramed_server::http::App;

use common::{Failure, TestDb, TestResult, raw, serve};

/// The messages a provider received, each as it came over the wire.
#[derive(Clone, Default)]
struct Inbox(Arc<Mutex<Vec<String>>>);

impl Inbox {
    fn messages(&self) -> Vec<String> {
        self.0.lock().map(|m| m.clone()).unwrap_or_default()
    }

    /// The code in the latest message to `email`.
    fn code_for(&self, email: &str) -> Option<String> {
        self.messages()
            .iter()
            .rev()
            .find(|message| message.contains(&format!("To: {email}")))?
            .lines()
            .find(|line| line.starts_with("tramed_code_"))
            .map(|line| line.trim().to_owned())
    }
}

/// Starts an SMTP server on this machine. Returns its URL and its inbox.
fn provider() -> Result<(String, Inbox), Failure> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("smtp://{}", listener.local_addr()?);
    let inbox = Inbox::default();
    let kept = inbox.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Ok(reading) = stream.try_clone() else {
                continue;
            };
            let (mut lines, mut out) = (BufReader::new(reading).lines(), stream);
            let mut say = |text: &str| out.write_all(format!("{text}\r\n").as_bytes()).is_ok();
            if !say("220 test provider") {
                continue;
            }
            let mut message: Option<String> = None;
            while let Some(Ok(line)) = lines.next() {
                let answered = match &mut message {
                    // Inside a message: a lone dot ends it.
                    Some(text) if line == "." => {
                        if let Ok(mut all) = kept.0.lock() {
                            all.push(std::mem::take(text));
                        }
                        message = None;
                        say("250 kept")
                    }
                    Some(text) => {
                        text.push_str(&line);
                        text.push('\n');
                        true
                    }
                    None if line.starts_with("EHLO") => say("250 test provider"),
                    None if line.starts_with("DATA") => {
                        message = Some(String::new());
                        say("354 go on")
                    }
                    None if line.starts_with("QUIT") => {
                        say("221 bye");
                        break;
                    }
                    None => say("250 ok"),
                };
                if !answered {
                    break;
                }
            }
        }
    });
    Ok((url, inbox))
}

/// A server that sends its codes through `smtp`. Returns its address.
fn server_sending_through(mut app: App, smtp: &str) -> Result<String, Failure> {
    app.mailer = Arc::new(SmtpMailer::new(
        smtp,
        "Tramed <sign-in@tramed.example>",
        "https://tramed.example",
    )?);
    Ok(serve(app)?)
}

fn ask(server: &str, email: &str) -> Result<(u16, Value), Failure> {
    let body = json!({ "email": email }).to_string();
    raw(None, "POST", &format!("{server}/v1/sign-in"), Some(&body))
}

fn confirm(server: &str, code: &str) -> Result<(u16, Value), Failure> {
    let body = json!({ "code": code }).to_string();
    raw(
        None,
        "POST",
        &format!("{server}/v1/sign-in/confirm"),
        Some(&body),
    )
}

#[test]
fn a_person_signs_in_with_the_code_they_received_by_email() -> TestResult {
    let (smtp, inbox) = provider()?;
    let (app, outbox) = tramed_server::testing::in_memory()?;
    let server = server_sending_through(app, &smtp)?;

    assert_eq!(ask(&server, " Ada@Example.org ")?, (200, json!({})));

    let received = inbox.messages();
    assert_eq!(received.len(), 1, "{received:?}");
    let message = &received[0];
    assert!(message.contains("To: ada@example.org"), "{message}");
    assert!(
        message.contains("From: Tramed <sign-in@tramed.example>"),
        "{message}"
    );
    assert!(
        message.contains("Subject: Your Tramed sign-in code"),
        "{message}"
    );
    assert!(
        message.contains("It works once, for 15 minutes."),
        "{message}"
    );
    // The code went by email and nowhere else.
    assert_eq!(outbox.last_code_for("ada@example.org"), None);

    let code = inbox
        .code_for("ada@example.org")
        .ok_or("no code in the email")?;
    // And in the link to click, as a mail reader shows it: the inbox keeps
    // lines ended by `\n`, and quoted-printable is undone.
    let read = message.replace("=\n", "").replace("=3D", "=");
    assert!(
        read.contains(&format!("https://tramed.example/login#code={code}")),
        "{message}"
    );
    let (status, signed_in) = confirm(&server, &code)?;
    assert_eq!(status, 200, "{signed_in}");
    assert_eq!(signed_in["person"]["email"], "ada@example.org");
    Ok(())
}

/// The limit, with any store of accounts behind the server.
fn no_more_than_five_codes_wait_for_one_address(server: &str, inbox: &Inbox) -> TestResult {
    for _ in 0..5 {
        assert_eq!(ask(server, "ada@example.org")?.0, 200);
    }
    let (status, refused) = ask(server, "ADA@example.org")?;
    assert_eq!(status, 429, "{refused}");
    assert_eq!(refused["error"]["code"], "too_many_sign_in_codes");
    // No sixth email: the address is not flooded.
    assert_eq!(inbox.messages().len(), 5);

    // It is one address's limit: someone else still gets their code.
    assert_eq!(ask(server, "grace@example.org")?.0, 200);
    assert_eq!(inbox.messages().len(), 6);

    // A code used makes room for another.
    let code = inbox.code_for("ada@example.org").ok_or("no code")?;
    assert_eq!(confirm(server, &code)?.0, 200);
    assert_eq!(ask(server, "ada@example.org")?.0, 200);
    assert_eq!(ask(server, "ada@example.org")?.0, 429);
    Ok(())
}

#[test]
fn no_more_than_five_codes_wait_for_one_address_in_memory() -> TestResult {
    let (smtp, inbox) = provider()?;
    let (app, _) = tramed_server::testing::in_memory()?;
    let server = server_sending_through(app, &smtp)?;
    no_more_than_five_codes_wait_for_one_address(&server, &inbox)
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn no_more_than_five_codes_wait_for_one_address_in_postgres() -> TestResult {
    let (smtp, inbox) = provider()?;
    let db = TestDb::migrated("email_limit")?;
    let database = Arc::new(db.database()?);
    let (mut app, _) = tramed_server::testing::in_memory()?;
    app.accounts = database.clone();
    app.organisations = database;
    let server = server_sending_through(app, &smtp)?;
    no_more_than_five_codes_wait_for_one_address(&server, &inbox)?;

    // A code too old to be used no longer counts.
    db.raw()?.batch_execute(
        "UPDATE sign_in_codes SET expires_at = now() - interval '1 second'
         WHERE email = 'ada@example.org'",
    )?;
    assert_eq!(ask(&server, "ada@example.org")?.0, 200);
    Ok(())
}

#[test]
fn when_the_provider_is_down_the_person_is_told_without_details() -> TestResult {
    // A port nothing listens on.
    let free = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let (app, _) = tramed_server::testing::in_memory()?;
    let server = server_sending_through(app, &format!("smtp://{free}"))?;

    let (status, answer) = ask(&server, "ada@example.org")?;
    assert_eq!(status, 500);
    assert_eq!(answer["error"]["code"], "internal");
    let said = answer.to_string();
    assert!(!said.contains(&free.port().to_string()), "{said}");
    assert!(!said.contains("smtp"), "{said}");
    Ok(())
}
