//! What the server's tests share.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use trame_client::HttpStore;
use trame_core::{SqliteStore, Store, StoreError};
use trame_server::accounts::{Accounts, Caller, Digest, Mailer, Person, first_name_for};
use trame_server::http::{App, Projects};
use trame_server::organisations::{
    Member, Organisation, Organisations, ProjectInfo, Removal, Role,
};
use trame_server::postgres::Database;

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Projects kept as SQLite files in a temporary directory.
pub struct SqliteProjects {
    dir: PathBuf,
    known: Mutex<Vec<ProjectInfo>>,
}

impl SqliteProjects {
    pub fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("trame-http-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            known: Mutex::default(),
        })
    }

    fn path(&self, project: u64) -> PathBuf {
        self.dir.join(format!("{project}.db"))
    }

    fn known(&self) -> Result<std::sync::MutexGuard<'_, Vec<ProjectInfo>>, StoreError> {
        self.known.lock().map_err(|_| locked())
    }
}

fn locked() -> StoreError {
    StoreError::Backend("a test left its data locked".into())
}

impl Drop for SqliteProjects {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Projects for SqliteProjects {
    fn create(&self, organisation: u64, name: &str) -> Result<ProjectInfo, StoreError> {
        let mut known = self.known()?;
        let project = ProjectInfo {
            id: known.len() as u64 + 1,
            name: name.to_owned(),
            organisation,
        };
        SqliteStore::open(self.path(project.id))?;
        known.push(project.clone());
        Ok(project)
    }

    fn in_organisation(&self, organisation: u64) -> Result<Vec<ProjectInfo>, StoreError> {
        let known = self.known()?;
        Ok(known
            .iter()
            .filter(|p| p.organisation == organisation)
            .cloned()
            .collect())
    }

    fn find(&self, project: u64) -> Result<Option<ProjectInfo>, StoreError> {
        Ok(self.known()?.iter().find(|p| p.id == project).cloned())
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
    fn create(&self, _: u64, _: &str) -> Result<ProjectInfo, StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn in_organisation(&self, _: u64) -> Result<Vec<ProjectInfo>, StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn find(&self, _: u64) -> Result<Option<ProjectInfo>, StoreError> {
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
        organisations: Arc::new(InMemoryOrganisations::default()),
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

impl InMemory {
    /// The name of the account with this address, if there is one.
    fn name_of(&self, email: &str) -> Option<String> {
        let state = self.state.lock().ok()?;
        state
            .people
            .iter()
            .find(|p| p.email == email)
            .map(|p| p.name.clone())
    }
}

/// An organisation with its members' addresses and roles.
type WithMembers = (Organisation, Vec<(String, Role)>);

/// Organisations kept in memory, with the same contract as the Postgres
/// ones.
#[derive(Default)]
pub struct InMemoryOrganisations {
    /// Each organisation with its members, in the order they were added.
    all: Mutex<Vec<WithMembers>>,
    /// Where the names of the members' accounts are read.
    accounts: Option<Arc<InMemory>>,
}

impl InMemoryOrganisations {
    pub fn beside(accounts: Arc<InMemory>) -> Self {
        Self {
            all: Mutex::default(),
            accounts: Some(accounts),
        }
    }
}

impl Organisations for InMemoryOrganisations {
    fn create(&self, name: &str, owner: &str) -> Result<Organisation, StoreError> {
        let mut all = self.all.lock().map_err(|_| locked())?;
        let organisation = Organisation {
            id: all.len() as u64 + 1,
            name: name.to_owned(),
        };
        all.push((organisation.clone(), vec![(owner.to_owned(), Role::Owner)]));
        Ok(organisation)
    }

    fn of(&self, email: &str) -> Result<Vec<(Organisation, Role)>, StoreError> {
        let all = self.all.lock().map_err(|_| locked())?;
        Ok(all
            .iter()
            .filter_map(|(organisation, members)| {
                let (_, role) = members.iter().find(|(member, _)| member == email)?;
                Some((organisation.clone(), *role))
            })
            .collect())
    }

    fn role(&self, organisation: u64, email: &str) -> Result<Option<Role>, StoreError> {
        Ok(self
            .of(email)?
            .into_iter()
            .find(|(found, _)| found.id == organisation)
            .map(|(_, role)| role))
    }

    fn members(&self, organisation: u64) -> Result<Vec<Member>, StoreError> {
        let all = self.all.lock().map_err(|_| locked())?;
        let Some((_, members)) = all.iter().find(|(found, _)| found.id == organisation) else {
            return Ok(Vec::new());
        };
        let mut members: Vec<Member> = members
            .iter()
            .map(|(email, role)| Member {
                email: email.clone(),
                role: *role,
                name: self.accounts.as_ref().and_then(|a| a.name_of(email)),
            })
            .collect();
        members.sort_by_key(|m| (m.role != Role::Owner, m.email.clone()));
        Ok(members)
    }

    fn invite(&self, organisation: u64, email: &str) -> Result<(), StoreError> {
        let mut all = self.all.lock().map_err(|_| locked())?;
        if let Some((_, members)) = all.iter_mut().find(|(found, _)| found.id == organisation)
            && !members.iter().any(|(member, _)| member == email)
        {
            members.push((email.to_owned(), Role::Member));
        }
        Ok(())
    }

    fn remove(&self, organisation: u64, email: &str) -> Result<Removal, StoreError> {
        let mut all = self.all.lock().map_err(|_| locked())?;
        let Some((_, members)) = all.iter_mut().find(|(found, _)| found.id == organisation) else {
            return Ok(Removal::NotAMember);
        };
        let Some(position) = members.iter().position(|(member, _)| member == email) else {
            return Ok(Removal::NotAMember);
        };
        let owners = members.iter().filter(|(_, r)| *r == Role::Owner).count();
        if members[position].1 == Role::Owner && owners <= 1 {
            return Ok(Removal::LastOwner);
        }
        members.remove(position);
        Ok(Removal::Removed)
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

pub type Failure = Box<dyn std::error::Error>;

/// A running server and the codes it "sent".
pub struct Server {
    pub address: String,
    pub outbox: Arc<Outbox>,
}

impl Server {
    /// A server that keeps everything in memory and in SQLite files.
    pub fn start() -> Result<Self, Failure> {
        let accounts = Arc::new(InMemory::default());
        Self::serving(
            Arc::new(SqliteProjects::new()?),
            accounts.clone(),
            Arc::new(InMemoryOrganisations::beside(accounts)),
        )
    }

    /// A server that keeps everything in `database`, as the binary does.
    pub fn on(database: Arc<Database>) -> Result<Self, Failure> {
        Self::serving(database.clone(), database.clone(), database)
    }

    fn serving(
        projects: Arc<dyn Projects>,
        accounts: Arc<dyn Accounts>,
        organisations: Arc<dyn Organisations>,
    ) -> Result<Self, Failure> {
        let outbox = Arc::new(Outbox::default());
        let address = serve(App {
            projects,
            accounts,
            organisations,
            mailer: outbox.clone(),
        })?;
        Ok(Self { address, outbox })
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    /// Signs `email` in the way a person does and returns the session's
    /// secret.
    pub fn sign_in(&self, email: &str) -> Result<String, Failure> {
        let body = json!({ "email": email }).to_string();
        let (status, answer) = raw(None, "POST", &self.url("/v1/sign-in"), Some(&body))?;
        if status != 200 {
            return Err(format!("asking for a code answered {status}: {answer}").into());
        }
        // The code goes to the address as the server keeps it.
        let code = self
            .outbox
            .last_code_for(&email.trim().to_lowercase())
            .ok_or("no code was sent")?;
        let (status, answer) = self.confirm(&code)?;
        if status != 200 {
            return Err(format!("the code was refused with {status}: {answer}").into());
        }
        text(&answer["secret"])
    }

    pub fn confirm(&self, code: &str) -> Result<(u16, Value), Failure> {
        let body = json!({ "code": code }).to_string();
        raw(None, "POST", &self.url("/v1/sign-in/confirm"), Some(&body))
    }

    /// Creates a token from a session and returns its secret.
    pub fn token(&self, session: &str) -> Result<String, Failure> {
        let (status, answer) = raw(
            Some(session),
            "POST",
            &self.url("/v1/tokens"),
            Some(r#"{"label":"work laptop"}"#),
        )?;
        if status != 200 {
            return Err(format!("creating a token answered {status}: {answer}").into());
        }
        text(&answer["secret"])
    }

    pub fn me(&self, credential: &str) -> Result<(u16, Value), Failure> {
        raw(Some(credential), "GET", &self.url("/v1/me"), None)
    }

    /// Creates an organisation owned by the session's person and returns
    /// its number.
    pub fn new_organisation(&self, session: &str, name: &str) -> Result<u64, Failure> {
        let body = json!({ "name": name }).to_string();
        let url = self.url("/v1/organisations");
        let (status, answer) = raw(Some(session), "POST", &url, Some(&body))?;
        if status != 200 {
            return Err(format!("creating an organisation answered {status}: {answer}").into());
        }
        answer["id"]
            .as_u64()
            .ok_or_else(|| format!("no number in {answer}").into())
    }

    /// Creates an organisation owned by the session's person, and a
    /// project in it. Returns the project's number.
    pub fn new_project(&self, session: &str) -> Result<u64, Failure> {
        let organisation = self.new_organisation(session, "Test")?;
        Ok(HttpStore::create_project(
            &self.address,
            session,
            organisation,
            "test",
        )?)
    }

    pub fn store(&self, project: u64, credential: &str) -> HttpStore {
        HttpStore::new(&self.address, project).signed_in(credential)
    }
}

pub fn text(value: &Value) -> Result<String, Failure> {
    Ok(value
        .as_str()
        .ok_or_else(|| format!("expected text, got {value}"))?
        .to_owned())
}

pub fn code_of(answer: &Value) -> &Value {
    &answer["error"]["code"]
}

/// A Postgres database of its own, with the Trame schema, dropped at the
/// end of the test.
pub struct TestDb {
    admin_url: String,
    url: String,
    name: String,
}

impl TestDb {
    pub fn migrated(tag: &str) -> Result<Self, Failure> {
        let admin_url = std::env::var("TRAME_TEST_POSTGRES_URL")
            .map_err(|_| "set TRAME_TEST_POSTGRES_URL to run the Postgres tests")?;
        let Some((server, _)) = admin_url.rsplit_once('/') else {
            return Err("TRAME_TEST_POSTGRES_URL must end with a database name".into());
        };
        let name = format!("trame_test_{tag}_{}", std::process::id());
        postgres::Client::connect(&admin_url, postgres::NoTls)?
            .batch_execute(&format!("CREATE DATABASE {name}"))?;
        let db = Self {
            url: format!("{server}/{name}"),
            admin_url,
            name,
        };
        db.database()?.migrate()?;
        Ok(db)
    }

    pub fn database(&self) -> Result<Database, StoreError> {
        Database::at(&self.url)
    }

    pub fn raw(&self) -> Result<postgres::Client, postgres::Error> {
        postgres::Client::connect(&self.url, postgres::NoTls)
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if let Ok(mut admin) = postgres::Client::connect(&self.admin_url, postgres::NoTls) {
            let _ = admin.batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name));
        }
    }
}
