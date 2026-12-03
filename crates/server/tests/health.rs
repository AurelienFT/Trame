//! The health route, and stopping without dropping a request.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use common::{Down, Failure, Server, TestDb, TestResult, raw, trusting};
use serde_json::json;
use tramed_core::{Archive, Store, StoreError};
use tramed_server::http::Projects;
use tramed_server::organisations::ProjectInfo;
use tramed_server::testing::{SqliteProjects, serve};

#[test]
fn health_answers_without_a_credential() -> TestResult {
    let server = Server::start()?;
    let (status, answer) = raw(None, "GET", &server.url("/v1/health"), None)?;
    assert_eq!(status, 200);
    assert_eq!(answer, json!({ "status": "ok" }));
    Ok(())
}

#[test]
fn health_says_so_when_the_storage_does_not_answer_and_not_why() -> TestResult {
    let address = serve(trusting(Arc::new(Down)))?;
    let (status, answer) = raw(None, "GET", &format!("{address}/v1/health"), None)?;
    assert_eq!(status, 503);
    assert_eq!(answer, json!({ "status": "unavailable" }));
    assert!(!answer.to_string().contains("hunter2"));
    Ok(())
}

#[test]
#[ignore = "needs TRAMED_TEST_POSTGRES_URL"]
fn health_asks_the_real_database() -> TestResult {
    let db = TestDb::migrated("health")?;
    let server = Server::on(Arc::new(db.database()?))?;
    let (status, answer) = raw(None, "GET", &server.url("/v1/health"), None)?;
    assert_eq!(status, 200);
    assert_eq!(answer, json!({ "status": "ok" }));
    Ok(())
}

/// Projects whose storage takes its time to say it is there, and tells the
/// test when it has been asked.
struct Slow {
    inner: SqliteProjects,
    asked: mpsc::SyncSender<()>,
}

impl Projects for Slow {
    fn create(
        &self,
        organisation: u64,
        name: &str,
        address: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        self.inner.create(organisation, name, address)
    }

    fn in_organisation(&self, organisation: u64) -> Result<Vec<ProjectInfo>, StoreError> {
        self.inner.in_organisation(organisation)
    }

    fn find(&self, project: u64) -> Result<Option<ProjectInfo>, StoreError> {
        self.inner.find(project)
    }

    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError> {
        self.inner.open(project)
    }

    fn import(
        &self,
        organisation: u64,
        named: (&str, &str),
        archive: &Archive,
        by: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        self.inner.import(organisation, named, archive, by)
    }

    fn set_main_branch(&self, project: u64, branch: &str) -> Result<(), StoreError> {
        self.inner.set_main_branch(project, branch)
    }

    fn set_play_again_after(&self, project: u64, days: Option<u32>) -> Result<(), StoreError> {
        self.inner.set_play_again_after(project, days)
    }

    fn reachable(&self) -> Result<(), StoreError> {
        let _ = self.asked.send(());
        std::thread::sleep(Duration::from_millis(400));
        self.inner.reachable()
    }
}

#[test]
fn a_request_in_progress_is_answered_when_the_server_is_asked_to_stop() -> TestResult {
    let (asked, was_asked) = mpsc::sync_channel(1);
    let (stop, stopped) = mpsc::channel::<()>();
    let app = trusting(Arc::new(Slow {
        inner: SqliteProjects::new()?,
        asked,
    }));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        // The stream of changes sends a line every few seconds.
        .enable_time()
        .build()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(SocketAddr::from((
        Ipv4Addr::LOCALHOST,
        0,
    ))))?;
    let address = format!("http://{}", listener.local_addr()?);
    let serving = std::thread::spawn(move || {
        runtime.block_on(tramed_server::http::serve(listener, app, async move {
            // Completes when the test sends, or drops, `stop`.
            let _ = tokio::task::spawn_blocking(move || stopped.recv()).await;
        }))
    });

    let url = format!("{address}/v1/health");
    let request =
        std::thread::spawn(move || raw(None, "GET", &url, None).map_err(|error| error.to_string()));
    // The server holds the request; now it is asked to stop.
    was_asked.recv_timeout(Duration::from_secs(5))?;
    stop.send(())?;

    let (status, answer) = request.join().map_err(|_| "the request panicked")??;
    assert_eq!(status, 200);
    assert_eq!(answer, json!({ "status": "ok" }));

    // It then stops by itself, and takes nothing more.
    serving.join().map_err(|_| "the server panicked")??;
    let after: Result<_, Failure> = raw(None, "GET", &format!("{address}/v1/health"), None);
    assert!(after.is_err(), "a stopped server still answered");
    Ok(())
}
