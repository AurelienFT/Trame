//! What the server's tests share.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use trame_core::{SqliteStore, Store, StoreError};
use trame_server::accounts::{Accounts, Caller, Digest, Mailer, Person, first_name_for};
use trame_server::http::{App, Projects};

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Projects kept as SQLite files in a temporary directory.
pub struct SqliteProjects {
    dir: PathBuf,
    last: AtomicU64,
}

impl SqliteProjects {
    pub fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("trame-http-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            last: AtomicU64::new(0),
        })
    }

    fn path(&self, project: u64) -> PathBuf {
        self.dir.join(format!("{project}.db"))
    }
}

impl Drop for SqliteProjects {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Projects for SqliteProjects {
    fn create(&self) -> Result<u64, StoreError> {
        let project = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        SqliteStore::open(self.path(project))?;
        Ok(project)
    }

    fn open(&self, project: u64) -> Result<Box<dyn Store + Send>, StoreError> {
        if !self.path(project).is_file() {
            return Err(StoreError::NotFound {
                what: "project",
                id: project,
            });
        }
        Ok(Box::new(SqliteStore::open(self.path(project))?))
    }
}

/// Projects whose storage is down, with a detail nobody outside should see.
pub struct Down;

impl Projects for Down {
    fn create(&self) -> Result<u64, StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn open(&self, _: u64) -> Result<Box<dyn Store + Send>, StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }
}

/// What a test sends when the server believes any caller.
pub const ANY_CREDENTIAL: &str = "anything";

/// Accounts that believe whoever comes with a credential, for the tests
/// that are about the store's rules and not about who is calling.
pub struct Trusting;

impl Accounts for Trusting {
    fn keep_sign_in_code(&self, _: &str, _: &Digest) -> Result<(), StoreError> {
        Err(StoreError::Backend("no sign-in in this test".into()))
    }

    fn redeem_sign_in_code(&self, _: &Digest, _: &Digest) -> Result<Option<Person>, StoreError> {
        Ok(None)
    }

    fn add_token(&self, _: u64, _: &str, _: &Digest) -> Result<(), StoreError> {
        Err(StoreError::Backend("no token in this test".into()))
    }

    fn caller(&self, _: &Digest) -> Result<Option<Caller>, StoreError> {
        Ok(Some(Caller::Trusted))
    }

    fn revoke(&self, _: &Digest) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A server over `projects` that believes its callers.
pub fn trusting(projects: Arc<dyn Projects>) -> App {
    App {
        projects,
        accounts: Arc::new(Trusting),
        mailer: Arc::new(Outbox::default()),
    }
}

/// Accounts kept in memory, with the same contract as the Postgres ones
/// except that nothing expires.
#[derive(Default)]
pub struct InMemory {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    codes: HashMap<Digest, String>,
    people: Vec<Person>,
    credentials: HashMap<Digest, Caller>,
}

impl InMemory {
    fn state(&self) -> Result<std::sync::MutexGuard<'_, State>, StoreError> {
        self.state
            .lock()
            .map_err(|_| StoreError::Backend("a test left the accounts locked".into()))
    }
}

impl Accounts for InMemory {
    fn keep_sign_in_code(&self, email: &str, code: &Digest) -> Result<(), StoreError> {
        self.state()?.codes.insert(code.clone(), email.to_owned());
        Ok(())
    }

    fn redeem_sign_in_code(
        &self,
        code: &Digest,
        session: &Digest,
    ) -> Result<Option<Person>, StoreError> {
        let mut state = self.state()?;
        let Some(email) = state.codes.remove(code) else {
            return Ok(None);
        };
        let known = state.people.iter().find(|p| p.email == email).cloned();
        let person = match known {
            Some(person) => person,
            None => {
                let person = Person {
                    id: state.people.len() as u64 + 1,
                    name: first_name_for(&email).to_owned(),
                    email,
                };
                state.people.push(person.clone());
                person
            }
        };
        state
            .credentials
            .insert(session.clone(), Caller::Session(person.clone()));
        Ok(Some(person))
    }

    fn add_token(&self, person: u64, _: &str, token: &Digest) -> Result<(), StoreError> {
        let mut state = self.state()?;
        let Some(person) = state.people.iter().find(|p| p.id == person).cloned() else {
            return Err(StoreError::Backend("no such person".into()));
        };
        state
            .credentials
            .insert(token.clone(), Caller::Token(person));
        Ok(())
    }

    fn caller(&self, credential: &Digest) -> Result<Option<Caller>, StoreError> {
        Ok(self.state()?.credentials.get(credential).cloned())
    }

    fn revoke(&self, credential: &Digest) -> Result<(), StoreError> {
        self.state()?.credentials.remove(credential);
        Ok(())
    }
}

/// Keeps the sign-in codes instead of sending them, so a test can read
/// the one a person would have received.
#[derive(Default)]
pub struct Outbox {
    sent: Mutex<Vec<(String, String)>>,
}

impl Outbox {
    /// The last code sent to `email`.
    pub fn last_code_for(&self, email: &str) -> Option<String> {
        let sent = self.sent.lock().ok()?;
        sent.iter()
            .rev()
            .find(|(to, _)| to == email)
            .map(|(_, code)| code.clone())
    }

    /// How many codes were sent.
    pub fn count(&self) -> usize {
        self.sent.lock().map_or(0, |sent| sent.len())
    }
}

impl Mailer for Outbox {
    fn send_sign_in_code(&self, email: &str, code: &str) -> Result<(), StoreError> {
        self.sent
            .lock()
            .map_err(|_| StoreError::Backend("a test left the outbox locked".into()))?
            .push((email.to_owned(), code.to_owned()));
        Ok(())
    }
}

/// Starts the server on a free port of this machine and returns its address.
/// It runs until the test process ends.
pub fn serve(app: App) -> Result<String, Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        .build()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(SocketAddr::from((
        Ipv4Addr::LOCALHOST,
        0,
    ))))?;
    let address = listener.local_addr()?;
    std::thread::spawn(move || {
        let _ = runtime.block_on(trame_server::http::serve(listener, app));
    });
    Ok(format!("http://{address}"))
}

/// Sends a request as it is, with `credential` if there is one, and returns
/// the status and the JSON body.
pub fn raw(
    credential: Option<&str>,
    method: &str,
    url: &str,
    body: Option<&str>,
) -> Result<(u16, Value), Box<dyn std::error::Error>> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let authorization = credential.map(|secret| format!("Bearer {secret}"));
    let mut response = if method == "GET" {
        let mut request = agent.get(url);
        if let Some(authorization) = &authorization {
            request = request.header("authorization", authorization);
        }
        request.call()?
    } else {
        let mut request = agent.post(url);
        if let Some(authorization) = &authorization {
            request = request.header("authorization", authorization);
        }
        match body {
            Some(body) => request
                .header("content-type", "application/json")
                .send(body)?,
            None => request.send_empty()?,
        }
    };
    let status = response.status().as_u16();
    Ok((status, response.body_mut().read_json()?))
}
