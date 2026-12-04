//! A page is told when its project changes, so that it stays up to date
//! without being reloaded.

mod common;

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use common::{Failure, Server, TestResult, raw};
use serde_json::json;
use tramed_core::{Actor, IntentKind, Store};

/// Listens to a project's changes as a page does, and hands over each
/// line the server sends. The channel closes when the stream ends.
fn listen(url: &str, credential: &str) -> Result<Receiver<String>, Failure> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build();
    let response = ureq::Agent::new_with_config(config)
        .get(url)
        .header("authorization", format!("Bearer {credential}"))
        .call()?;
    if response.status().as_u16() != 200 {
        return Err(format!("listening answered {}", response.status()).into());
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert_eq!(content_type, "text/event-stream");
    assert_eq!(
        response
            .headers()
            .get("x-accel-buffering")
            .and_then(|value| value.to_str().ok()),
        Some("no")
    );
    let (lines, received) = mpsc::channel();
    std::thread::spawn(move || {
        let reader = BufReader::new(response.into_body().into_reader());
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    Ok(received)
}

/// Whether a `changed` event arrives within `wait`, whole: its name, some
/// data, and the empty line that ends it. A browser drops an event that
/// carries no data, so one without would never reach the page.
fn told(received: &Receiver<String>, wait: Duration) -> bool {
    let until = std::time::Instant::now() + wait;
    let (mut named, mut has_data) = (false, false);
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match received.recv_timeout(left) {
            Ok(line) if line == "event: changed" => named = true,
            Ok(line)
                if line
                    .strip_prefix("data:")
                    .is_some_and(|data| !data.trim().is_empty()) =>
            {
                has_data = true;
            }
            Ok(line) if line.is_empty() => {
                if named && has_data {
                    return true;
                }
                (named, has_data) = (false, false);
            }
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

const SOON: Duration = Duration::from_secs(5);
const A_MOMENT: Duration = Duration::from_millis(400);

#[test]
fn a_page_is_told_when_anyone_writes_to_its_project() -> TestResult {
    let server = Server::start()?;
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let other = server.new_project(&ada)?;
    let changes = server.url(&format!("/v1/projects/{project}/changes"));

    let page = listen(&changes, &ada)?;
    let second_page = listen(&changes, &ada)?;
    assert!(!told(&page, A_MOMENT), "told before anything happened");

    // Someone else's tool writes, with a token: an agent's session, a
    // hook, the project's CI.
    let token = server.token(&ada)?;
    let mut store = server.store(project, &token);
    let claude = Actor::agent("claude")?;
    store.file_signal("A test is flaky", &claude)?;
    assert!(told(&page, SOON), "a write was not announced");
    assert!(told(&second_page, SOON), "only one page was told");

    // Each write is announced, whatever it is.
    let intent = store.propose_intent(IntentKind::Feature, "Checkout", "Asked for", &claude)?;
    assert!(told(&page, SOON));
    store.propose_criterion(intent.id(), "Checks out", &claude)?;
    assert!(told(&page, SOON));
    // A setting of the project too.
    let setting = server.url(&format!("/v1/projects/{project}/play-again-after"));
    let week = json!({ "days": 7 }).to_string();
    assert_eq!(raw(Some(&ada), "POST", &setting, Some(&week))?.0, 200);
    assert!(told(&page, SOON));
    while told(&second_page, A_MOMENT) {}

    // Reading tells nobody.
    store.signals()?;
    store.intents()?;
    assert!(!told(&page, A_MOMENT), "a read was announced");
    // Nor does a write that was refused.
    assert!(store.file_signal("  ", &claude).is_err());
    assert!(!told(&page, A_MOMENT), "a refused write was announced");
    // Nor a write to another project.
    server
        .store(other, &token)
        .file_signal("Elsewhere", &claude)?;
    assert!(
        !told(&page, A_MOMENT),
        "another project's write was announced"
    );
    assert!(!told(&second_page, A_MOMENT));

    // The other project's page hears its own.
    let elsewhere = listen(&server.url(&format!("/v1/projects/{other}/changes")), &ada)?;
    server
        .store(other, &token)
        .file_signal("Elsewhere again", &claude)?;
    assert!(told(&elsewhere, SOON));
    assert!(!told(&page, A_MOMENT));
    Ok(())
}

#[test]
fn only_someone_who_reaches_the_project_listens() -> TestResult {
    let server = Server::start()?;
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let changes = server.url(&format!("/v1/projects/{project}/changes"));

    let (status, _) = raw(None, "GET", &changes, None)?;
    assert_eq!(status, 401);
    let grace = server.sign_in("grace@example.org")?;
    let (status, hidden) = raw(Some(&grace), "GET", &changes, None)?;
    let missing = server.url("/v1/projects/999/changes");
    let (_, absent) = raw(Some(&grace), "GET", &missing, None)?;
    assert_eq!(status, 404);
    // The same answer as for a project that does not exist, but for the
    // number asked for.
    assert_eq!(hidden["error"]["code"], absent["error"]["code"]);
    Ok(())
}

#[test]
fn a_page_that_listens_does_not_keep_the_server_from_stopping() -> TestResult {
    let (app, outbox) = tramed_server::testing::in_memory()?;
    let (stop, stopped) = mpsc::channel::<()>();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        .enable_time()
        .build()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(SocketAddr::from((
        Ipv4Addr::LOCALHOST,
        0,
    ))))?;
    let address = format!("http://{}", listener.local_addr()?);
    let serving = std::thread::spawn(move || {
        runtime.block_on(tramed_server::http::serve(listener, app, async move {
            let _ = tokio::task::spawn_blocking(move || stopped.recv()).await;
        }))
    });
    let server = Server { address, outbox };
    let ada = server.sign_in("ada@example.org")?;
    let project = server.new_project(&ada)?;
    let page = listen(
        &server.url(&format!("/v1/projects/{project}/changes")),
        &ada,
    )?;

    stop.send(())?;
    // The stream ends, and the server stops by itself.
    let ended = loop {
        match page.recv_timeout(SOON) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break true,
            Err(mpsc::RecvTimeoutError::Timeout) => break false,
        }
    };
    assert!(
        ended,
        "the stream was still open after the server was asked to stop"
    );
    serving.join().map_err(|_| "the server panicked")??;
    Ok(())
}

fn post(server: &Server, credential: &str, path: &str, body: serde_json::Value) -> TestResult {
    let (status, answer) = raw(
        Some(credential),
        "POST",
        &server.url(path),
        Some(&body.to_string()),
    )?;
    if status != 200 {
        return Err(format!("{path} answered {status}: {answer}").into());
    }
    Ok(())
}

#[test]
fn the_lists_of_projects_and_people_are_told_what_changes_in_an_organisation() -> TestResult {
    let server = Server::start()?;
    let ada = server.sign_in("ada@example.org")?;
    let grace = server.sign_in("grace@example.org")?;
    let engines = server.new_organisation(&ada, "Engines")?;
    let projects = format!("/v1/organisations/{engines}/projects");
    let members = format!("/v1/organisations/{engines}/members");
    let everything = server.url("/v1/changes");

    let hers = listen(&everything, &ada)?;
    let graces = listen(&everything, &grace)?;
    assert!(!told(&hers, A_MOMENT));

    // A project is created, from a terminal: the list in her browser hears.
    let token = server.token(&ada)?;
    post(&server, &token, &projects, json!({ "name": "Web" }))?;
    assert!(told(&hers, SOON), "a new project was not announced");
    // Someone who is not in the organisation hears nothing of it.
    assert!(!told(&graces, A_MOMENT), "a stranger was told");

    // Grace is invited: she is told, and so is whoever lists the people.
    post(
        &server,
        &ada,
        &members,
        json!({ "email": "grace@example.org" }),
    )?;
    assert!(told(&graces, SOON), "the person invited was not told");
    assert!(told(&hers, SOON));
    // From then on she hears what happens there.
    post(&server, &token, &projects, json!({ "name": "API" }))?;
    assert!(told(&graces, SOON));
    assert!(told(&hers, SOON));

    // What is written inside a project is that project's business.
    server
        .store(1, &token)
        .file_signal("A test is flaky", &Actor::agent("claude")?)?;
    assert!(
        !told(&hers, A_MOMENT),
        "a write in a project reached the lists"
    );

    // Removed, she is told once, so that her list loses the organisation,
    // and then hears no more.
    let removal = format!("{members}/removal");
    post(
        &server,
        &ada,
        &removal,
        json!({ "email": "grace@example.org" }),
    )?;
    assert!(told(&graces, SOON), "the person removed was not told");
    assert!(told(&hers, SOON));
    post(&server, &token, &projects, json!({ "name": "Docs" }))?;
    assert!(told(&hers, SOON));
    assert!(!told(&graces, A_MOMENT), "someone removed still hears");

    // A refused write tells nobody.
    let (status, _) = raw(
        Some(&token),
        "POST",
        &server.url(&projects),
        Some(&json!({ "name": "docs" }).to_string()),
    )?;
    assert_eq!(status, 409);
    assert!(!told(&hers, A_MOMENT));

    let (status, _) = raw(None, "GET", &everything, None)?;
    assert_eq!(status, 401);
    Ok(())
}
