//! What the server's tests share.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::sync::Arc;

use serde_json::{Value, json};
use tramed_client::HttpStore;
use tramed_core::{Archive, Store, StoreError};
use tramed_server::accounts::{Accounts, Caller, Digest, Person};
use tramed_server::http::{App, Projects};
use tramed_server::organisations::{Organisations, ProjectInfo};
use tramed_server::postgres::Database;
#[allow(unused_imports)]
pub use tramed_server::testing::{InMemoryOrganisations, Outbox, SqliteProjects, serve};

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Projects whose storage is down, with a detail nobody outside should see.
pub struct Down;

impl Projects for Down {
    fn create(&self, _: u64, _: &str, _: &str) -> Result<Option<ProjectInfo>, StoreError> {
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

    fn reachable(&self) -> Result<(), StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn set_main_branch(&self, _: u64, _: &str) -> Result<(), StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn set_play_again_after(&self, _: u64, _: Option<u32>) -> Result<(), StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }

    fn import(
        &self,
        _: u64,
        _: (&str, &str),
        _: &Archive,
        _: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        Err(StoreError::Backend("password=hunter2 rejected".into()))
    }
}

/// What a test sends when the server believes any caller.
pub const ANY_CREDENTIAL: &str = "anything";

/// Accounts that believe whoever comes with a credential, for the tests
/// that are about the store's rules and not about who is calling.
pub struct Trusting;

impl Accounts for Trusting {
    fn keep_sign_in_code(&self, _: &str, _: &Digest) -> Result<bool, StoreError> {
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
        cookies: Default::default(),
        changes: Default::default(),
    }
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
        let (app, outbox) = tramed_server::testing::in_memory()?;
        Ok(Self {
            address: serve(app)?,
            outbox,
        })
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
            cookies: Default::default(),
            changes: Default::default(),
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
        // No two organisations share a name: each call makes its own.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let organisation = self.new_organisation(session, &format!("Test {n}"))?;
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

/// A Postgres database of its own, with the Tramed schema, dropped at the
/// end of the test.
pub struct TestDb {
    admin_url: String,
    url: String,
    name: String,
}

impl TestDb {
    pub fn migrated(tag: &str) -> Result<Self, Failure> {
        let admin_url = std::env::var("TRAMED_TEST_POSTGRES_URL")
            .map_err(|_| "set TRAMED_TEST_POSTGRES_URL to run the Postgres tests")?;
        let Some((server, _)) = admin_url.rsplit_once('/') else {
            return Err("TRAMED_TEST_POSTGRES_URL must end with a database name".into());
        };
        let name = format!("tramed_test_{tag}_{}", std::process::id());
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
