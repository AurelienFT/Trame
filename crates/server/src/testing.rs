//! A server that keeps everything on this machine, for tests.
//!
//! Behind the `testing` feature. The server's own tests use it, and so do
//! the tests of the `tramed` binary, which need a server to talk to without
//! needing Postgres. Nothing here is for real use: accounts and
//! organisations live in memory and are gone with the process.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use tramed_core::{Archive, Moment, SqliteStore, Store, StoreError};

use crate::accounts::{Accounts, Caller, Digest, Mailer, Person, first_name_for};
use crate::http::{App, Projects};
use crate::organisations::{
    DEFAULT_MAIN_BRANCH, DEFAULT_PLAY_AGAIN_AFTER_DAYS, Import, Member, Organisation,
    Organisations, ProjectInfo, Removal, Role,
};

/// Projects kept as SQLite files in a temporary directory.
pub struct SqliteProjects {
    dir: PathBuf,
    known: Mutex<Vec<ProjectInfo>>,
}

impl SqliteProjects {
    pub fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tramed-http-{}-{n}", std::process::id()));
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

/// Whether a project of the organisation already has this address.
fn taken(known: &[ProjectInfo], organisation: u64, address: &str) -> bool {
    known
        .iter()
        .any(|p| p.organisation == organisation && p.address == address)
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
    fn create(
        &self,
        organisation: u64,
        name: &str,
        address: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        let mut known = self.known()?;
        if taken(&known, organisation, address) {
            return Ok(None);
        }
        let project = ProjectInfo {
            id: known.len() as u64 + 1,
            name: name.to_owned(),
            organisation,
            address: address.to_owned(),
            main_branch: DEFAULT_MAIN_BRANCH.to_owned(),
            play_again_after_days: Some(DEFAULT_PLAY_AGAIN_AFTER_DAYS),
            imported: None,
        };
        SqliteStore::open(self.path(project.id))?;
        known.push(project.clone());
        Ok(Some(project))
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

    fn import(
        &self,
        organisation: u64,
        (name, address): (&str, &str),
        archive: &Archive,
        by: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        let mut known = self.known()?;
        if taken(&known, organisation, address) {
            return Ok(None);
        }
        // A file of its own, so that a refused archive leaves no project:
        // the number is only taken once the archive is in.
        let draft = self.dir.join("import.db");
        let _ = std::fs::remove_file(&draft);
        let restored = SqliteStore::open(&draft).and_then(|mut store| store.restore(archive));
        if let Err(refused) = restored {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(self.dir.join(format!("import.db{suffix}")));
            }
            return Err(refused);
        }
        let project = ProjectInfo {
            id: known.len() as u64 + 1,
            name: name.to_owned(),
            organisation,
            address: address.to_owned(),
            main_branch: DEFAULT_MAIN_BRANCH.to_owned(),
            play_again_after_days: Some(DEFAULT_PLAY_AGAIN_AFTER_DAYS),
            imported: Some(Import {
                by: by.to_owned(),
                at: Moment::now(),
            }),
        };
        for suffix in ["", "-wal", "-shm"] {
            let from = self.dir.join(format!("import.db{suffix}"));
            if from.exists() {
                let to = format!("{}{suffix}", self.path(project.id).display());
                std::fs::rename(from, to).map_err(|e| StoreError::Backend(Box::new(e)))?;
            }
        }
        known.push(project.clone());
        Ok(Some(project))
    }

    fn set_main_branch(&self, project: u64, branch: &str) -> Result<(), StoreError> {
        let mut known = self.known()?;
        match known.iter_mut().find(|p| p.id == project) {
            Some(found) => {
                found.main_branch = branch.to_owned();
                Ok(())
            }
            None => Err(StoreError::NotFound {
                what: "project",
                id: project,
            }),
        }
    }

    fn set_play_again_after(&self, project: u64, days: Option<u32>) -> Result<(), StoreError> {
        let mut known = self.known()?;
        match known.iter_mut().find(|p| p.id == project) {
            Some(found) => {
                found.play_again_after_days = days;
                Ok(())
            }
            None => Err(StoreError::NotFound {
                what: "project",
                id: project,
            }),
        }
    }

    fn reachable(&self) -> Result<(), StoreError> {
        if self.dir.is_dir() {
            Ok(())
        } else {
            Err(StoreError::Backend("the test's directory is gone".into()))
        }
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
    fn keep_sign_in_code(&self, email: &str, code: &Digest) -> Result<bool, StoreError> {
        let mut state = self.state()?;
        let waiting = state.codes.values().filter(|kept| *kept == email).count();
        if waiting >= crate::accounts::MAX_WAITING_CODES {
            return Ok(false);
        }
        state.codes.insert(code.clone(), email.to_owned());
        Ok(true)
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
    fn create(
        &self,
        name: &str,
        address: &str,
        owner: &str,
    ) -> Result<Option<Organisation>, StoreError> {
        let mut all = self.all.lock().map_err(|_| locked())?;
        if all.iter().any(|(found, _)| found.address == address) {
            return Ok(None);
        }
        let organisation = Organisation {
            id: all.len() as u64 + 1,
            name: name.to_owned(),
            address: address.to_owned(),
        };
        all.push((organisation.clone(), vec![(owner.to_owned(), Role::Owner)]));
        Ok(Some(organisation))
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
pub fn serve(app: App) -> std::io::Result<String> {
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
    let address = listener.local_addr()?;
    std::thread::spawn(move || {
        let _ = runtime.block_on(crate::http::serve(listener, app, std::future::pending()));
    });
    Ok(format!("http://{address}"))
}

/// An [`App`] that keeps everything in memory and in SQLite files, and the
/// outbox its sign-in codes go to.
pub fn in_memory() -> std::io::Result<(App, Arc<Outbox>)> {
    let accounts = Arc::new(InMemory::default());
    let outbox = Arc::new(Outbox::default());
    let app = App {
        projects: Arc::new(SqliteProjects::new()?),
        accounts: accounts.clone(),
        organisations: Arc::new(InMemoryOrganisations::beside(accounts)),
        mailer: outbox.clone(),
        cookies: Default::default(),
        changes: Default::default(),
    };
    Ok((app, outbox))
}
