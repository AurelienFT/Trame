//! `tramed login`, `tramed logout` and `tramed whoami`.
//!
//! Signing in happens once per machine, in a terminal, outside any agent
//! session. The person receives a code by email and types it here; the
//! binary exchanges it for a session, uses the session to create a token,
//! ends the session and keeps only the token. A token cannot approve an
//! intent or decide who is in an organisation: those stay with the person,
//! in the web app.

use std::io::{BufRead, Write};

use tramed_client::Server;

use crate::credentials;
use crate::error::CliError;

/// What the token made by `tramed login` is called on the server.
const TOKEN_LABEL: &str = "tramed command-line tool";

fn terminal(source: std::io::Error) -> CliError {
    CliError::Io {
        path: "the terminal".into(),
        source,
    }
}

/// Asks a question and reads one line of answer.
fn ask(
    question: &str,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<String, CliError> {
    write!(output, "{question}").map_err(terminal)?;
    output.flush().map_err(terminal)?;
    let mut answer = String::new();
    input.read_line(&mut answer).map_err(terminal)?;
    let answer = answer.trim();
    if answer.is_empty() {
        return Err(CliError::Connect(
            "nothing was typed, so nothing was done.".to_owned(),
        ));
    }
    Ok(answer.to_owned())
}

/// Signs the person in to `server` and keeps a token for it.
pub fn login(
    server: &str,
    email: Option<String>,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<(), CliError> {
    let address = credentials::address(server);
    let remote = Server::at(&address);
    let email = match email {
        Some(email) => email,
        None => ask("Your email address: ", input, output)?,
    };
    remote.start_sign_in(&email)?;
    let code = ask(
        &format!(
            "A sign-in code was sent to {}.\nPaste it here: ",
            email.trim()
        ),
        input,
        output,
    )?;
    let session = remote.finish_sign_in(&code)?;
    let token = remote.issue_token(&session.secret, TOKEN_LABEL);
    // The session was only needed to make the token. Whether or not that
    // worked, it is not kept, so it is ended; if ending fails it expires
    // by itself.
    let _ = remote.sign_out(&session.secret);
    let kept_in = credentials::save(&address, &token?)?;
    writeln!(
        output,
        "Signed in to {address} as {} ({}).\nYour sign-in is kept in {}.",
        session.person.name,
        session.person.email,
        kept_in.display()
    )
    .map_err(terminal)
}

/// Ends the sign-in kept for `server`, here and on the server.
pub fn logout(server: &str) -> Result<String, CliError> {
    let address = credentials::address(server);
    let Some(token) = credentials::forget(&address)? else {
        return Ok(format!("You were not signed in to {address}.\n"));
    };
    Ok(match Server::at(&address).sign_out(&token) {
        Ok(()) => format!("Signed out of {address}.\n"),
        Err(failure) if failure.is_not_signed_in() => format!("Signed out of {address}.\n"),
        // Said plainly: the token is gone from this machine, and may still
        // work for someone who copied it.
        Err(failure) => format!(
            "Your sign-in was removed from this machine, but the server was not told: \
             {failure}.\nIt stays valid there until it is ended.\n"
        ),
    })
}

/// Says who the server takes this machine for.
pub fn whoami(server: &str) -> Result<String, CliError> {
    let address = credentials::address(server);
    let token = credentials::token_for(&address)?.ok_or_else(|| CliError::NotSignedIn {
        server: address.clone(),
    })?;
    let me = Server::at(&address).me(&token)?;
    Ok(format!(
        "Signed in to {address} as {} ({}).\n",
        me.person.name, me.person.email
    ))
}
