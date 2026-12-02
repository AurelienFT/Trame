//! Where a project's Tramed files live, and `tramed init`.
//!
//! This is the only place that knows where a project is kept. Commands get
//! a `Store` from here and never touch SQLite, paths or the network
//! themselves, so the same commands run on the local database and on a
//! project kept on a server (decisions 0004 and 0006).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tramed_client::{HttpStore, Server};
use tramed_core::{Archive, SqliteStore, Store};

use crate::error::CliError;
use crate::{config, credentials};

/// Directory for local state, at the repository root. Not committed.
const STATE_DIR: &str = ".tramed";
/// The database file inside [`STATE_DIR`].
const DATABASE: &str = "tramed.db";
/// Project configuration, at the repository root. Committed.
const CONFIG: &str = "tramed.toml";
/// The line added to `.gitignore`.
const IGNORE_LINE: &str = ".tramed/";

const CONFIG_TEMPLATE: &str = "\
# Tramed configuration. Commit this file; it is reviewed like code.
#
# Autonomy zones set stricter rules for parts of the repository.
# They are described in docs/decisions/0002-autonomy-zones.md of the Tramed
# project. This version of Tramed does not enforce them yet.
#
# [[zone]]
# name = \"payments\"
# paths = [\"crates/payments/**\"]
# agent_runs = \"needs_person\"   # an agent needs a person's go-ahead on the plan step
# min_level = \"T3\"              # Done needs at least Double-checked
# person_check = true           # a person must take part in the proof
";

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The root of the git repository that contains `start`.
pub fn find_root(start: &Path) -> Result<PathBuf, CliError> {
    start
        .ancestors()
        // `.git` is a directory in a normal clone and a file in a worktree.
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_owned)
        .ok_or_else(|| CliError::NotInGitRepository {
            start: start.to_owned(),
        })
}

/// What `tramed init` did.
#[derive(Debug, PartialEq, Eq)]
pub struct InitReport {
    /// The repository root.
    pub root: PathBuf,
    /// The database did not exist and was created.
    pub created_database: bool,
    /// `tramed.toml` did not exist and was created.
    pub created_config: bool,
    /// `.tramed/` was added to `.gitignore`.
    pub updated_gitignore: bool,
}

impl InitReport {
    fn changed_something(&self) -> bool {
        self.created_database || self.created_config || self.updated_gitignore
    }
}

impl fmt::Display for InitReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.changed_something() {
            return writeln!(
                f,
                "Tramed is already set up in {}. Nothing changed.",
                self.root.display()
            );
        }
        writeln!(f, "Tramed is set up in {}.", self.root.display())?;
        if self.created_database {
            writeln!(f, "  created  {STATE_DIR}/{DATABASE}")?;
        }
        if self.created_config {
            writeln!(f, "  created  {CONFIG}")?;
        }
        if self.updated_gitignore {
            writeln!(f, "  updated  .gitignore (added {IGNORE_LINE})")?;
        }
        if self.created_config || self.updated_gitignore {
            writeln!(f, "Commit {CONFIG} and .gitignore.")?;
        }
        Ok(())
    }
}

/// Sets up Tramed in the repository that contains `start`. Safe to run again:
/// it only adds what is missing and never overwrites.
pub fn init(start: &Path) -> Result<InitReport, CliError> {
    let root = find_root(start)?;

    let state_dir = root.join(STATE_DIR);
    fs::create_dir_all(&state_dir).map_err(io(&state_dir))?;
    let database = state_dir.join(DATABASE);
    let created_database = !database.exists();
    // Opening creates the file and brings its schema up to date.
    SqliteStore::open(&database)?;

    let config = root.join(CONFIG);
    let created_config = !config.exists();
    if created_config {
        fs::write(&config, CONFIG_TEMPLATE).map_err(io(&config))?;
    }

    let updated_gitignore = ignore_state_dir(&root)?;

    Ok(InitReport {
        root,
        created_database,
        created_config,
        updated_gitignore,
    })
}

/// How long a command waits for the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patience {
    /// A person is waiting for the answer.
    Command,
    /// A hook of an agent session: it must never hold the session up.
    Hook,
}

impl Patience {
    fn timeout(self) -> Duration {
        match self {
            Self::Command => Duration::from_secs(10),
            Self::Hook => Duration::from_secs(3),
        }
    }
}

/// Opens the project that contains `start`. Returns the repository root and
/// the store. Commands use the store through the `Store` trait only.
///
/// This is where the backend is chosen. A repository connected to a server
/// (`[server]` in `tramed.toml`) uses the project kept there. Otherwise it
/// uses the local database, which is how Tramed itself is developed.
pub fn open(start: &Path, patience: Patience) -> Result<(PathBuf, Box<dyn Store>), CliError> {
    let root = find_root(start)?;
    if let Some(link) = config::link(&root)? {
        let token = credentials::token_for(&link.url)?.ok_or_else(|| CliError::NotSignedIn {
            server: credentials::address(&link.url),
        })?;
        let store =
            HttpStore::with_timeout(&link.url, link.project, patience.timeout()).signed_in(&token);
        return Ok((root, Box::new(store)));
    }
    let database = root.join(STATE_DIR).join(DATABASE);
    if !database.is_file() {
        return Err(CliError::NotInitialised { root });
    }
    let store = SqliteStore::open(&database)?;
    Ok((root, Box::new(store)))
}

/// Which online project to connect a repository to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Choice {
    /// An existing project, by its number.
    pub project: Option<u64>,
    /// A new project, by its name.
    pub new: Option<String>,
    /// The organisation the new project goes in, when the person belongs
    /// to several.
    pub organisation: Option<u64>,
    /// Whether the new project starts with what this machine recorded.
    pub import: bool,
}

/// Connects the repository that contains `start` to a project on `server`.
/// Returns what to tell the person, and whether the repository is now
/// connected.
pub fn connect(start: &Path, server: &str, choice: &Choice) -> Result<(String, bool), CliError> {
    let root = find_root(start)?;
    let address = credentials::address(server);
    if let Some(link) = config::link(&root)? {
        let same = credentials::address(&link.url) == address
            && choice.new.is_none()
            && choice.project.is_none_or(|wanted| wanted == link.project);
        if same {
            return Ok((
                format!(
                    "This repository is already connected to project {} of {address}. \
                     Nothing changed.\n",
                    link.project
                ),
                true,
            ));
        }
        return Err(CliError::Connect(format!(
            "this repository is already connected to project {} of {}. To connect it \
             elsewhere, remove the [server] section of {} first.",
            link.project,
            link.url,
            config::FILE
        )));
    }
    // Read what this machine recorded before asking the server anything:
    // without it there is nothing to move.
    let local = if choice.import {
        Some(Local::read(&root)?)
    } else {
        None
    };
    let token = credentials::token_for(&address)?.ok_or_else(|| CliError::NotSignedIn {
        server: address.clone(),
    })?;
    let remote = Server::at(&address);
    let memberships = remote.organisations(&token)?;
    if memberships.is_empty() {
        return Err(CliError::Connect(format!(
            "you are not in any organisation on {address} yet. Create one in the web app, \
             or ask someone to invite you, then run this again."
        )));
    }

    let project = if let Some(name) = &choice.new {
        let organisation = match (choice.organisation, memberships.as_slice()) {
            (Some(wanted), _) => wanted,
            (None, [only]) => only.organisation.id,
            (None, several) => {
                let mut listed = String::new();
                for membership in several {
                    listed.push_str(&format!(
                        "\n  {}  {}",
                        membership.organisation.id, membership.organisation.name
                    ));
                }
                return Err(CliError::Connect(format!(
                    "you are in several organisations. Say which one the project goes in \
                     with `--organisation <number>`:{listed}"
                )));
            }
        };
        match &local {
            Some(local) => {
                remote.import_project(&token, organisation, name, local.archive.clone())?
            }
            None => remote.create_project(&token, organisation, name)?,
        }
    } else {
        let mut reachable = Vec::new();
        for membership in &memberships {
            for project in remote.projects(&token, membership.organisation.id)? {
                reachable.push((membership.organisation.name.clone(), project));
            }
        }
        match choice.project {
            Some(wanted) => reachable
                .into_iter()
                .map(|(_, project)| project)
                .find(|project| project.id == wanted)
                .ok_or_else(|| {
                    CliError::Connect(format!(
                        "there is no project {wanted} that you can reach on {address}."
                    ))
                })?,
            None => {
                let mut text = String::new();
                if reachable.is_empty() {
                    text.push_str("There is no project yet in your organisations.\n");
                } else {
                    text.push_str("Projects you can reach:\n");
                    for (organisation, project) in &reachable {
                        text.push_str(&format!(
                            "  {}  {} ({organisation})\n",
                            project.id, project.name
                        ));
                    }
                    text.push_str(&format!(
                        "Connect to one with `tramed init --server {address} --project <number>`.\n"
                    ));
                }
                text.push_str(&format!(
                    "Start a new one with `tramed init --server {address} --new <name>`.\n"
                ));
                return Ok((text, false));
            }
        }
    };

    config::write_link(
        &root,
        CONFIG_TEMPLATE,
        &config::Link {
            url: address.clone(),
            project: project.id,
        },
    )?;
    let mut text = format!(
        "This repository is connected to project {} \"{}\" of {address}.\n  \
         updated  {}\nCommit {}: whoever clones the repository works on the same project, \
         after their own `tramed login`.\n",
        project.id,
        project.name,
        config::FILE,
        config::FILE
    );
    match &local {
        Some(local) => text.push_str(&local.report()),
        None if root.join(STATE_DIR).join(DATABASE).is_file() => text.push_str(&format!(
            "What was recorded in {STATE_DIR}/ on this machine is not moved to the server, \
             and is no longer used. To start a project with it instead, use `--new <name> \
             --import`.\n"
        )),
        None => {}
    }
    Ok((text, true))
}

/// What this machine recorded for the repository, read to be moved to a
/// server.
struct Local {
    archive: Archive,
    /// The intents a person approved here. Approvals are not moved.
    approved: Vec<u64>,
}

impl Local {
    /// Reads the local database. This is the one place that needs SQLite
    /// itself and not the `Store` trait: moving a project out of the local
    /// database is about that database.
    fn read(root: &Path) -> Result<Self, CliError> {
        let database = root.join(STATE_DIR).join(DATABASE);
        if !database.is_file() {
            return Err(CliError::Connect(format!(
                "there is nothing to import: this repository has no {STATE_DIR}/{DATABASE}. \
                 Leave `--import` out to start an empty project."
            )));
        }
        let store = SqliteStore::open(&database)?;
        let approved = store
            .intents()?
            .iter()
            .filter(|intent| intent.is_approved())
            .map(|intent| intent.id().get())
            .collect();
        Ok(Self {
            archive: store.archive()?,
            approved,
        })
    }

    /// What was moved, and what the person still has to do.
    fn report(&self) -> String {
        let archive = &self.archive;
        let criteria: usize = archive.intents.iter().map(|i| i.criteria.len()).sum();
        let mut text = format!(
            "Moved from {STATE_DIR}/ with their numbers, authors and dates:\n  \
             {} intents with {criteria} criteria, {} proofs, {} runs, {} plans, {} decisions, \
             {} signals\n",
            archive.intents.len(),
            archive.proofs.len(),
            archive.runs.len(),
            archive.plans.len(),
            archive.decisions.len(),
            archive.signals.len(),
        );
        if !self.approved.is_empty() {
            let numbers: Vec<String> = self.approved.iter().map(u64::to_string).collect();
            text.push_str(&format!(
                "Approvals are not moved. Approve again in the web app: intent {}.\n",
                numbers.join(", ")
            ));
        }
        text.push_str(&format!(
            "{STATE_DIR}/ is kept as it is and is no longer used.\n"
        ));
        text
    }
}

/// Makes sure `.gitignore` ignores the state directory. Returns whether the
/// file was changed.
fn ignore_state_dir(root: &Path) -> Result<bool, CliError> {
    let path = root.join(".gitignore");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io(&path)(e)),
    };
    let already = existing.lines().any(|line| {
        let line = line.trim();
        let line = line.strip_prefix('/').unwrap_or(line);
        line.strip_suffix('/').unwrap_or(line) == STATE_DIR
    });
    if already {
        return Ok(false);
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(IGNORE_LINE);
    text.push('\n');
    fs::write(&path, text).map_err(io(&path))?;
    Ok(true)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use tramed_core::Actor;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A temporary directory, removed on drop.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new() -> std::io::Result<Self> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("tramed-cli-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir)?;
            // Resolve symlinks (macOS temp dirs) so paths compare equal.
            Ok(Self(dir.canonicalize()?))
        }

        /// A temporary directory that looks like a git repository.
        pub(crate) fn repo() -> std::io::Result<Self> {
            let dir = Self::new()?;
            fs::create_dir(dir.path().join(".git"))?;
            Ok(dir)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn init_creates_the_database_the_config_and_the_ignore_rule() -> TestResult {
        let repo = TempDir::repo()?;
        let report = init(repo.path())?;
        assert_eq!(
            report,
            InitReport {
                root: repo.path().to_owned(),
                created_database: true,
                created_config: true,
                updated_gitignore: true,
            }
        );
        assert!(repo.path().join(".tramed/tramed.db").is_file());
        assert_eq!(
            fs::read_to_string(repo.path().join("tramed.toml"))?,
            CONFIG_TEMPLATE
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(".gitignore"))?,
            ".tramed/\n"
        );
        Ok(())
    }

    #[test]
    fn the_database_created_by_init_is_usable() -> TestResult {
        let repo = TempDir::repo()?;
        init(repo.path())?;
        let mut store = SqliteStore::open(repo.path().join(".tramed/tramed.db"))?;
        store.file_signal("it works", &Actor::person("Ada")?)?;
        assert_eq!(store.signals()?.len(), 1);
        Ok(())
    }

    #[test]
    fn running_init_again_changes_nothing_and_keeps_the_data() -> TestResult {
        let repo = TempDir::repo()?;
        init(repo.path())?;
        let database = repo.path().join(".tramed/tramed.db");
        SqliteStore::open(&database)?.file_signal("keep me", &Actor::person("Ada")?)?;
        fs::write(repo.path().join("tramed.toml"), "# mine\n")?;

        let again = init(repo.path())?;
        assert!(!again.changed_something());
        assert_eq!(
            fs::read_to_string(repo.path().join("tramed.toml"))?,
            "# mine\n"
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(".gitignore"))?,
            ".tramed/\n"
        );
        assert_eq!(SqliteStore::open(&database)?.signals()?.len(), 1);
        assert!(again.to_string().contains("already set up"));
        Ok(())
    }

    #[test]
    fn init_from_a_subdirectory_sets_up_the_repository_root() -> TestResult {
        let repo = TempDir::repo()?;
        let deep = repo.path().join("crates/core/src");
        fs::create_dir_all(&deep)?;
        let report = init(&deep)?;
        assert_eq!(report.root, repo.path());
        assert!(repo.path().join("tramed.toml").is_file());
        assert!(!deep.join("tramed.toml").exists());
        Ok(())
    }

    #[test]
    fn a_worktree_where_dot_git_is_a_file_counts_as_a_repository() -> TestResult {
        let dir = TempDir::new()?;
        fs::write(dir.path().join(".git"), "gitdir: /elsewhere\n")?;
        assert_eq!(find_root(dir.path())?, dir.path());
        Ok(())
    }

    #[test]
    fn init_outside_a_git_repository_is_refused_and_creates_nothing() -> TestResult {
        let dir = TempDir::new()?;
        let refused = init(dir.path());
        assert!(matches!(refused, Err(CliError::NotInGitRepository { .. })));
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn an_existing_gitignore_is_kept_and_extended() -> TestResult {
        let repo = TempDir::repo()?;
        fs::write(repo.path().join(".gitignore"), "/target")?;
        assert!(init(repo.path())?.updated_gitignore);
        assert_eq!(
            fs::read_to_string(repo.path().join(".gitignore"))?,
            "/target\n.tramed/\n"
        );
        Ok(())
    }

    #[test]
    fn an_existing_ignore_rule_in_any_spelling_is_not_duplicated() -> TestResult {
        for rule in [
            ".tramed",
            ".tramed/",
            "/.tramed",
            "/.tramed/",
            "  /.tramed/  ",
        ] {
            let repo = TempDir::repo()?;
            let before = format!("/target\n{rule}\n");
            fs::write(repo.path().join(".gitignore"), &before)?;
            assert!(!init(repo.path())?.updated_gitignore, "{rule:?}");
            assert_eq!(fs::read_to_string(repo.path().join(".gitignore"))?, before);
        }
        Ok(())
    }

    #[test]
    fn a_similar_looking_rule_does_not_count() -> TestResult {
        let repo = TempDir::repo()?;
        fs::write(
            repo.path().join(".gitignore"),
            ".tramed-cache/\n# .tramed/\n",
        )?;
        assert!(init(repo.path())?.updated_gitignore);
        Ok(())
    }

    #[test]
    fn open_gives_the_store_after_init_and_asks_for_init_before() -> TestResult {
        let repo = TempDir::repo()?;
        assert!(matches!(
            open(repo.path(), Patience::Command),
            Err(CliError::NotInitialised { .. })
        ));
        init(repo.path())?;
        let (root, mut store) = open(&repo.path().join(".tramed"), Patience::Command)?;
        assert_eq!(root, repo.path());
        store.file_signal("s", &Actor::person("Ada")?)?;
        assert_eq!(store.signals()?.len(), 1);
        Ok(())
    }

    #[test]
    fn the_report_lists_what_was_created() -> TestResult {
        let repo = TempDir::repo()?;
        let text = init(repo.path())?.to_string();
        for expected in [
            "Tramed is set up in",
            "created  .tramed/tramed.db",
            "created  tramed.toml",
            "updated  .gitignore (added .tramed/)",
            "Commit tramed.toml and .gitignore.",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        Ok(())
    }
}
