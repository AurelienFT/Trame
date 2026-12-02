//! A browser's session: kept in a cookie the page's code cannot read
//! (decision 0007).

mod common;

use serde_json::{Value, json};
use tramed_server::http::{Cookies, session_cookie};

use common::{Failure, Server, TestResult};

/// What came back: the status, the `Set-Cookie` header if any, the body.
struct Answer {
    status: u16,
    set_cookie: Option<String>,
    body: Value,
}

/// Sends a request with exactly these headers, as a browser or a page
/// would.
fn send(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<Answer, Failure> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = if method == "GET" {
        let mut request = agent.get(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.call()?
    } else {
        let mut request = agent.post(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        match body {
            Some(body) => request.send(body)?,
            None => request.send_empty()?,
        }
    };
    Ok(Answer {
        status: response.status().as_u16(),
        set_cookie: response
            .headers()
            .get("set-cookie")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        body: response.body_mut().read_json()?,
    })
}

const JSON: (&str, &str) = ("content-type", "application/json");

/// Signs `email` in as a browser does. Returns the `Cookie` header the
/// browser would send from then on, and the answer.
fn sign_in_browser(server: &Server, email: &str) -> Result<(String, Answer), Failure> {
    let asked = json!({ "email": email }).to_string();
    send("POST", &server.url("/v1/sign-in"), &[JSON], Some(&asked))?;
    let code = server.outbox.last_code_for(email).ok_or("no code sent")?;
    let confirm = json!({ "code": code, "cookie": true }).to_string();
    let answer = send(
        "POST",
        &server.url("/v1/sign-in/confirm"),
        &[JSON],
        Some(&confirm),
    )?;
    let set = answer.set_cookie.clone().ok_or("no cookie was set")?;
    let pair = set.split(';').next().ok_or("empty cookie")?.to_owned();
    Ok((pair, answer))
}

#[test]
fn a_browser_gets_its_session_in_a_cookie_and_never_sees_the_secret() -> TestResult {
    let server = Server::start()?;
    let (cookie, answer) = sign_in_browser(&server, "ada@example.org")?;

    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.body,
        json!({ "person": { "id": 1, "name": "ada", "email": "ada@example.org" } })
    );
    assert!(!answer.body.to_string().contains("tramed_session_"));

    let set = answer.set_cookie.unwrap_or_default();
    assert!(set.starts_with("tramed_session=tramed_session_"), "{set}");
    for attribute in [
        "; HttpOnly",
        "; SameSite=Strict",
        "; Path=/v1",
        "; Max-Age=2592000",
        "; Secure",
    ] {
        assert!(set.contains(attribute), "`{attribute}` missing from {set}");
    }

    // The cookie alone is the session: a person, signed in themselves.
    let me = send("GET", &server.url("/v1/me"), &[("cookie", &cookie)], None)?;
    assert_eq!(me.status, 200);
    assert_eq!(me.body["signed_in_with"], "session");
    assert_eq!(me.body["person"]["email"], "ada@example.org");

    // Among other cookies too.
    let among = format!("theme=dark; {cookie}; other=1");
    let me = send("GET", &server.url("/v1/me"), &[("cookie", &among)], None)?;
    assert_eq!(me.status, 200);
    Ok(())
}

#[test]
fn the_cookie_does_what_a_session_does() -> TestResult {
    let server = Server::start()?;
    let (cookie, _) = sign_in_browser(&server, "ada@example.org")?;
    let with_cookie = [("cookie", cookie.as_str()), JSON];

    let organisation = send(
        "POST",
        &server.url("/v1/organisations"),
        &with_cookie,
        Some(r#"{"name":"Engines"}"#),
    )?;
    assert_eq!(organisation.status, 200, "{}", organisation.body);
    let project = send(
        "POST",
        &server.url("/v1/organisations/1/projects"),
        &with_cookie,
        Some(r#"{"name":"engine"}"#),
    )?;
    assert_eq!(project.status, 200, "{}", project.body);
    let project = project.body["id"].as_u64().ok_or("no project number")?;

    // Approving an intent is reserved to a person signed in themselves:
    // the cookie is that.
    let ada = json!({ "kind": "person", "name": "whoever" });
    let base = server.url(&format!("/v1/projects/{project}"));
    let intent = json!({ "kind": "feature", "title": "T", "reason": "R", "by": ada }).to_string();
    let proposed = send(
        "POST",
        &format!("{base}/intents"),
        &with_cookie,
        Some(&intent),
    )?;
    assert_eq!(proposed.status, 200, "{}", proposed.body);
    let criterion = json!({ "statement": "It works", "by": ada }).to_string();
    send(
        "POST",
        &format!("{base}/intents/1/criteria"),
        &with_cookie,
        Some(&criterion),
    )?;
    let approval = json!({ "by": ada }).to_string();
    let approved = send(
        "POST",
        &format!("{base}/intents/1/approval"),
        &with_cookie,
        Some(&approval),
    )?;
    assert_eq!(approved.status, 200, "{}", approved.body);

    let snapshot = send(
        "GET",
        &format!("{base}/snapshot"),
        &[("cookie", &cookie)],
        None,
    )?;
    assert_eq!(snapshot.status, 200);
    assert_eq!(snapshot.body["name"], "engine");
    Ok(())
}

#[test]
fn a_write_that_rides_on_the_cookie_must_be_built_on_purpose() -> TestResult {
    let server = Server::start()?;
    let (cookie, _) = sign_in_browser(&server, "ada@example.org")?;
    let only_cookie = [("cookie", cookie.as_str())];

    // What a form on another site could send: no JSON, no special header.
    let empty = send("POST", &server.url("/v1/sign-out"), &only_cookie, None)?;
    assert_eq!(empty.status, 403);
    assert_eq!(empty.body["error"]["code"], "not_allowed");
    let form = send(
        "POST",
        &server.url("/v1/organisations"),
        &[
            ("cookie", cookie.as_str()),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        Some("name=Mine"),
    )?;
    assert_eq!(form.status, 403);
    let text = send(
        "POST",
        &server.url("/v1/organisations"),
        &[("cookie", cookie.as_str()), ("content-type", "text/plain")],
        Some(r#"{"name":"Mine"}"#),
    )?;
    assert_eq!(text.status, 403);

    // Nothing happened: no organisation, and the session still stands.
    let mine = send("GET", &server.url("/v1/organisations"), &only_cookie, None)?;
    assert_eq!((mine.status, mine.body), (200, json!([])));

    // Reading needs nothing more than the cookie.
    assert_eq!(
        send("GET", &server.url("/v1/me"), &only_cookie, None)?.status,
        200
    );
    Ok(())
}

#[test]
fn signing_out_ends_the_session_and_makes_the_browser_forget_the_cookie() -> TestResult {
    let server = Server::start()?;
    let (cookie, _) = sign_in_browser(&server, "ada@example.org")?;
    let deliberate = [("cookie", cookie.as_str()), ("x-tramed-request", "1")];

    let out = send("POST", &server.url("/v1/sign-out"), &deliberate, None)?;
    assert_eq!(out.status, 200, "{}", out.body);
    let forget = out.set_cookie.unwrap_or_default();
    assert!(forget.starts_with("tramed_session=;"), "{forget}");
    assert!(forget.contains("; Max-Age=0"), "{forget}");

    // A copy of the cookie kept somewhere is useless: the session is over
    // on the server, not only forgotten by the browser.
    let me = send("GET", &server.url("/v1/me"), &[("cookie", &cookie)], None)?;
    assert_eq!(me.status, 401);
    Ok(())
}

#[test]
fn outside_a_browser_nothing_changes() -> TestResult {
    let server = Server::start()?;

    // Without asking for a cookie, the secret is in the answer and no
    // cookie is set: this is what `tramed login` does.
    let secret = server.sign_in("ada@example.org")?;
    let asked = json!({ "email": "grace@example.org" }).to_string();
    send("POST", &server.url("/v1/sign-in"), &[JSON], Some(&asked))?;
    let code = server
        .outbox
        .last_code_for("grace@example.org")
        .ok_or("no code")?;
    let confirm = json!({ "code": code }).to_string();
    let plain = send(
        "POST",
        &server.url("/v1/sign-in/confirm"),
        &[JSON],
        Some(&confirm),
    )?;
    assert_eq!(plain.status, 200);
    assert_eq!(plain.set_cookie, None);
    assert!(plain.body["secret"].is_string());

    // A bearer credential writes without a JSON body, as before.
    let bearer = format!("Bearer {secret}");
    let out = send(
        "POST",
        &server.url("/v1/sign-out"),
        &[("authorization", &bearer)],
        None,
    )?;
    assert_eq!(out.status, 200, "{}", out.body);

    // When both are sent, the bearer credential is the one that counts.
    let (cookie, _) = sign_in_browser(&server, "lin@example.org")?;
    let token = server.token(&server.sign_in("ada@example.org")?)?;
    let bearer = format!("Bearer {token}");
    let me = send(
        "GET",
        &server.url("/v1/me"),
        &[("authorization", &bearer), ("cookie", &cookie)],
        None,
    )?;
    assert_eq!(me.body["signed_in_with"], "token");
    assert_eq!(me.body["person"]["email"], "ada@example.org");
    Ok(())
}

#[test]
fn a_refused_code_sets_no_cookie() -> TestResult {
    let server = Server::start()?;
    let confirm = json!({ "code": "tramed_code_nope", "cookie": true }).to_string();
    let refused = send(
        "POST",
        &server.url("/v1/sign-in/confirm"),
        &[JSON],
        Some(&confirm),
    )?;
    assert_eq!(refused.status, 422);
    assert_eq!(refused.body["error"]["code"], "sign_in_code_refused");
    assert_eq!(refused.set_cookie, None);
    Ok(())
}

#[test]
fn the_cookie_is_marked_secure_unless_plain_http_is_asked_for() -> TestResult {
    let secure = session_cookie(Some("s"), Cookies::Secure).ok_or("no cookie")?;
    assert!(secure.to_str()?.ends_with("; Secure"));
    let plain = session_cookie(Some("s"), Cookies::PlainHttp).ok_or("no cookie")?;
    assert!(!plain.to_str()?.contains("Secure"));
    assert!(plain.to_str()?.contains("HttpOnly; SameSite=Strict"));
    Ok(())
}
