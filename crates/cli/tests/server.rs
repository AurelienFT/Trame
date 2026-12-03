//! The real `tramed` binary against a real server.
//!
//! The server runs in this process and keeps everything in memory and in
//! SQLite files (`tramed_server::testing`), so these tests need neither
//! Postgres nor a network. The binary is a separate process and reaches it
//! over HTTP, as it reaches any server.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tramed_client::{HttpStore, Server};
use tramed_core::{Actor, Store};
use tramed_server::testing::Outbox;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Failure = Box<dyn std::error::Error>;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tramed-online-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.canonicalize()?))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A server on this machine and the sign-in codes it "sent".
struct Online {
    address: String,
    outbox: Arc<Outbox>,
}

impl Online {
    fn start() -> Result<Self, Failure> {
        let (app, outbox) = tramed_server::testing::in_memory()?;
        Ok(Self {
            address: tramed_server::testing::serve(app)?,
            outbox,
        })
    }

    fn remote(&self) -> Server {
        Server::at(&self.address)
    }

    /// The code sent to `email`, once more than `already` codes have been
    /// sent: an earlier code for the same address is not the one to type.
    fn code_for(&self, email: &str, already: usize) -> Result<String, Failure> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if self.outbox.count() > already
                && let Some(code) = self.outbox.last_code_for(email)
            {
                return Ok(code);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(format!("no code was sent to {email}").into())
    }

    /// Signs `email` in as a browser would and returns the session.
    fn session(&self, email: &str) -> Result<String, Failure> {
        let already = self.outbox.count();
        self.remote().start_sign_in(email)?;
        let code = self.code_for(email, already)?;
        Ok(self.remote().finish_sign_in(&code)?.secret)
    }
}

/// One person's machine: a repository and the place their sign-in is kept.
struct Machine {
    repo: TempDir,
    config: TempDir,
}

impl Machine {
    fn new(name: &str) -> Result<Self, Failure> {
        let repo = TempDir::new()?;
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", name],
            &["config", "user.email", "someone@example.invalid"],
        ] {
            let out = Command::new("git")
                .args(args)
                .current_dir(repo.path())
                .output()?;
            assert!(out.status.success(), "git {args:?}");
        }
        Ok(Self {
            repo,
            config: TempDir::new()?,
        })
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tramed"));
        command
            .args(args)
            .current_dir(self.repo.path())
            .env("TRAMED_CONFIG_DIR", self.config.path())
            .env_remove("TRAMED_TOKEN")
            .env_remove("CLAUDE_PROJECT_DIR")
            // These tests may themselves run in CI.
            .env_remove("GITHUB_HEAD_REF")
            .env_remove("GITHUB_REF_NAME");
        command
    }

    fn tramed(&self, args: &[&str]) -> std::io::Result<Output> {
        self.command(args).stdin(Stdio::null()).output()
    }

    /// Runs a command and writes `input` to its standard input.
    fn tramed_given(&self, args: &[&str], input: &str) -> std::io::Result<Output> {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input.as_bytes())?;
        }
        child.wait_with_output()
    }

    /// Runs `tramed login` the way a person does: asks for the code, then
    /// types the one that arrived. `typed` replaces the real code.
    fn login(&self, online: &Online, email: &str, typed: Option<&str>) -> Result<Output, Failure> {
        let already = online.outbox.count();
        let mut child = self
            .command(&["login", "--server", &online.address, "--email", email])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let code = online.code_for(email, already)?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        writeln!(stdin, "{}", typed.unwrap_or(&code))?;
        drop(stdin);
        Ok(child.wait_with_output()?)
    }

    fn credentials(&self) -> PathBuf {
        self.config.path().join("credentials.toml")
    }

    /// The token `tramed login` kept for the server.
    fn token(&self, online: &Online) -> Result<String, Failure> {
        let file: toml::Table = std::fs::read_to_string(self.credentials())?.parse()?;
        Ok(file["servers"][online.address.as_str()]["token"]
            .as_str()
            .ok_or("no token")?
            .to_owned())
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Ada, signed in on her machine, in an organisation of her own. Returns
/// her browser session too.
fn ada_signed_in(online: &Online) -> Result<(Machine, String, u64), Failure> {
    let machine = Machine::new("Ada Lovelace")?;
    let out = machine.login(online, "ada@example.org", None)?;
    assert!(out.status.success(), "{}", stderr(&out));
    let session = online.session("ada@example.org")?;
    let organisation = online.remote().create_organisation(&session, "Engines")?.id;
    Ok((machine, session, organisation))
}

// --- Signing in --------------------------------------------------------------

#[test]
fn login_keeps_a_token_outside_the_repository_and_whoami_knows_the_person() -> TestResult {
    let online = Online::start()?;
    let machine = Machine::new("Ada Lovelace")?;
    assert!(!machine.credentials().exists());

    let out = machine.login(&online, "ada@example.org", None)?;
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    assert!(
        said.contains("A sign-in code was sent to ada@example.org."),
        "{said}"
    );
    assert!(
        said.contains(&format!(
            "Signed in to {} as ada (ada@example.org).",
            online.address
        )),
        "{said}"
    );

    // What is kept is a token, in the person's own files, for them only.
    let token = machine.token(&online)?;
    assert!(token.starts_with("tramed_token_"), "{token}");
    assert!(!said.contains(&token));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(machine.credentials())?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Nothing was written in the repository.
    let in_repo: Vec<_> = std::fs::read_dir(machine.repo.path())?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(in_repo, [".git"]);

    // The server takes the token for a tool of Ada's, not for Ada herself.
    let me = online.remote().me(&token)?;
    assert_eq!(me.person.email, "ada@example.org");
    assert_eq!(
        me.signed_in_with,
        tramed_api::account::CredentialKind::Token
    );

    let who = machine.tramed(&["whoami", "--server", &online.address])?;
    assert_eq!(
        stdout(&who),
        format!(
            "Signed in to {} as ada (ada@example.org).\n",
            online.address
        )
    );
    Ok(())
}

#[test]
fn a_wrong_code_signs_nobody_in() -> TestResult {
    let online = Online::start()?;
    let machine = Machine::new("Ada Lovelace")?;
    let out = machine.login(&online, "ada@example.org", Some("tramed_code_guess"))?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("sign-in code is not valid"),
        "{}",
        stderr(&out)
    );
    assert!(!machine.credentials().exists());

    let who = machine.tramed(&["whoami", "--server", &online.address])?;
    assert_eq!(who.status.code(), Some(1));
    assert!(
        stderr(&who).contains("Run `tramed login`"),
        "{}",
        stderr(&who)
    );
    Ok(())
}

#[test]
fn logout_ends_the_token_here_and_on_the_server() -> TestResult {
    let online = Online::start()?;
    let (machine, _, _) = ada_signed_in(&online)?;
    let token = machine.token(&online)?;

    let out = machine.tramed(&["logout", "--server", &online.address])?;
    assert_eq!(stdout(&out), format!("Signed out of {}.\n", online.address));
    assert!(!std::fs::read_to_string(machine.credentials())?.contains(&token));
    let refused = online.remote().me(&token);
    assert!(refused.is_err_and(|failure| failure.is_not_signed_in()));

    let again = machine.tramed(&["logout", "--server", &online.address])?;
    assert!(
        stdout(&again).contains("You were not signed in"),
        "{}",
        stdout(&again)
    );
    Ok(())
}

#[test]
fn a_command_about_a_server_says_when_none_is_named() -> TestResult {
    let machine = Machine::new("Ada Lovelace")?;
    for command in ["login", "logout", "whoami"] {
        let out = machine.tramed(&[command])?;
        assert_eq!(out.status.code(), Some(1));
        assert!(
            stderr(&out).contains("--server <address>"),
            "{}",
            stderr(&out)
        );
    }
    Ok(())
}

// --- Connecting a repository -------------------------------------------------

#[test]
fn init_connects_the_repository_and_the_commands_write_to_the_server() -> TestResult {
    let online = Online::start()?;
    let (machine, session, _) = ada_signed_in(&online)?;
    let server = online.address.as_str();

    // Nothing chosen yet: the person is shown what they can do.
    let listed = machine.tramed(&["init", "--server", server])?;
    assert_eq!(listed.status.code(), Some(1));
    assert!(
        stdout(&listed).contains("There is no project yet"),
        "{}",
        stdout(&listed)
    );
    assert!(
        stdout(&listed).contains("--new <name>"),
        "{}",
        stdout(&listed)
    );
    assert!(!machine.repo.path().join("tramed.toml").exists());

    let out = machine.tramed(&["init", "--server", server, "--new", "difference engine"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("connected to project 1 \"difference engine\""),
        "{}",
        stdout(&out)
    );

    // The link is in the committed file; no secret, and no local database.
    let config = std::fs::read_to_string(machine.repo.path().join("tramed.toml"))?;
    let parsed: toml::Table = config.parse()?;
    assert_eq!(parsed["server"]["url"].as_str(), Some(server));
    assert_eq!(parsed["server"]["project"].as_integer(), Some(1));
    assert!(!config.contains("tramed_token_"));
    assert!(config.starts_with("# Tramed configuration."), "{config}");
    assert!(!machine.repo.path().join(".tramed").exists());

    let again = machine.tramed(&["init", "--server", server])?;
    assert!(again.status.success());
    assert!(
        stdout(&again).contains("already connected to project 1"),
        "{}",
        stdout(&again)
    );
    assert_eq!(
        std::fs::read_to_string(machine.repo.path().join("tramed.toml"))?,
        config
    );

    // A command of the first slice, unchanged, now writes to the server.
    let out = machine.tramed(&[
        "intent",
        "propose",
        "--title",
        "Carry the one",
        "--reason",
        "Sums are wrong",
    ])?;
    assert!(out.status.success(), "{}", stderr(&out));
    let on_server = HttpStore::new(server, 1).signed_in(&session).intents()?;
    assert_eq!(on_server.len(), 1);
    assert_eq!(on_server[0].title(), "Carry the one");
    // git calls her "Ada Lovelace"; the server records the account.
    assert_eq!(on_server[0].proposed_by(), &Actor::person("ada")?);

    let shown = stdout(&machine.tramed(&["intent", "show", "1"])?);
    assert!(shown.contains("Intent 1: Carry the one"), "{shown}");
    // `whoami` needs no address in a connected repository.
    assert!(stdout(&machine.tramed(&["whoami"])?).contains("as ada"));
    Ok(())
}

#[test]
fn a_teammate_who_clones_the_repository_works_on_the_same_project() -> TestResult {
    let online = Online::start()?;
    let (ada, session, organisation) = ada_signed_in(&online)?;
    let server = online.address.as_str();
    assert!(
        ada.tramed(&["init", "--server", server, "--new", "engine"])?
            .status
            .success()
    );
    ada.tramed(&["intent", "propose", "--title", "From Ada", "--reason", "r"])?;

    // Grace clones: she gets tramed.toml, and nothing else of Ada's.
    let grace = Machine::new("Grace Hopper")?;
    std::fs::copy(
        ada.repo.path().join("tramed.toml"),
        grace.repo.path().join("tramed.toml"),
    )?;

    // Not signed in yet: she is told what to run.
    let out = grace.tramed(&["intent", "list"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("Run `tramed login`"),
        "{}",
        stderr(&out)
    );

    // Signed in but not invited: the project does not exist for her.
    assert!(
        grace
            .login(&online, "grace@example.org", None)?
            .status
            .success()
    );
    let out = grace.tramed(&["intent", "list"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("no project with id 1"),
        "{}",
        stderr(&out)
    );

    // Ada invites her, in the app.
    let invited = ureq::post(format!("{server}/v1/organisations/{organisation}/members"))
        .header("authorization", format!("Bearer {session}"))
        .send_json(serde_json::json!({ "email": "grace@example.org" }))?;
    assert_eq!(invited.status().as_u16(), 200);

    let listed = stdout(&grace.tramed(&["intent", "list"])?);
    assert!(listed.contains("From Ada"), "{listed}");
    grace.tramed(&[
        "intent",
        "propose",
        "--title",
        "From Grace",
        "--reason",
        "r",
    ])?;
    let listed = stdout(&ada.tramed(&["intent", "list"])?);
    assert!(listed.contains("From Grace"), "{listed}");

    // An existing project is connected to by its number.
    let third = Machine::new("Ada Lovelace")?;
    assert!(
        third
            .login(&online, "ada@example.org", None)?
            .status
            .success()
    );
    let choices = stdout(&third.tramed(&["init", "--server", server])?);
    assert!(choices.contains("1  engine (Engines)"), "{choices}");
    let out = third.tramed(&["init", "--server", server, "--project", "1"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&third.tramed(&["intent", "list"])?).contains("From Grace"));
    let out = third.tramed(&["init", "--server", server, "--project", "7"])?;
    assert_eq!(out.status.code(), Some(1));
    Ok(())
}

#[test]
fn connecting_needs_a_sign_in_an_organisation_and_a_project_one_can_reach() -> TestResult {
    let online = Online::start()?;
    let server = online.address.as_str();
    let machine = Machine::new("Lin")?;

    let out = machine.tramed(&["init", "--server", server, "--new", "x"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("Run `tramed login`"),
        "{}",
        stderr(&out)
    );

    assert!(
        machine
            .login(&online, "lin@example.org", None)?
            .status
            .success()
    );
    let out = machine.tramed(&["init", "--server", server, "--new", "x"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("not in any organisation"),
        "{}",
        stderr(&out)
    );

    // In two organisations: she has to say which.
    let session = online.session("lin@example.org")?;
    online.remote().create_organisation(&session, "First")?;
    let second = online.remote().create_organisation(&session, "Second")?.id;
    let out = machine.tramed(&["init", "--server", server, "--new", "x"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("--organisation <number>"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("Second"), "{}", stderr(&out));

    let out = machine.tramed(&["init", "--server", server, "--project", "41"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("no project 41"), "{}", stderr(&out));
    assert!(!machine.repo.path().join("tramed.toml").exists());

    let chosen = second.to_string();
    let out = machine.tramed(&[
        "init",
        "--server",
        server,
        "--new",
        "x",
        "--organisation",
        &chosen,
    ])?;
    assert!(out.status.success(), "{}", stderr(&out));
    let projects = online.remote().projects(&session, second)?;
    assert_eq!(projects.len(), 1);

    // Connected: it cannot be connected elsewhere by accident.
    let out = machine.tramed(&["init", "--server", "http://127.0.0.1:9", "--new", "y"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("already connected"),
        "{}",
        stderr(&out)
    );
    Ok(())
}

#[test]
fn a_token_in_the_environment_is_used_without_any_file() -> TestResult {
    let online = Online::start()?;
    let (ada, session, _) = ada_signed_in(&online)?;
    let server = online.address.as_str();
    assert!(
        ada.tramed(&["init", "--server", server, "--new", "engine"])?
            .status
            .success()
    );
    let token = online.remote().issue_token(&session, "ci")?;

    let ci = Machine::new("ci")?;
    std::fs::copy(
        ada.repo.path().join("tramed.toml"),
        ci.repo.path().join("tramed.toml"),
    )?;
    let out = ci
        .command(&["intent", "list"])
        .env("TRAMED_TOKEN", &token)
        .stdin(Stdio::null())
        .output()?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!ci.credentials().exists());
    Ok(())
}

// --- An agent session --------------------------------------------------------

#[test]
fn an_agent_session_writes_to_the_server_through_the_hooks_and_the_mcp_server() -> TestResult {
    let online = Online::start()?;
    let (machine, session, _) = ada_signed_in(&online)?;
    let server = online.address.as_str();
    assert!(
        machine
            .tramed(&["init", "--server", server, "--new", "engine"])?
            .status
            .success()
    );

    let started = machine.tramed_given(
        &["hook", "session-start"],
        r#"{"session_id":"abc","hook_event_name":"SessionStart"}"#,
    )?;
    assert!(started.status.success(), "{}", stderr(&started));
    assert!(
        stdout(&started).starts_with("Tramed: this session is recorded as run 1."),
        "{}",
        stdout(&started)
    );

    let calls = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_intent","arguments":{"title":"From an agent","reason":"Test","criteria":["It works"]}}}"#,
    ]
    .join("\n");
    let mcp = machine.tramed_given(&["mcp"], &format!("{calls}\n"))?;
    assert!(mcp.status.success(), "{}", stderr(&mcp));
    let last: serde_json::Value =
        serde_json::from_str(stdout(&mcp).lines().last().ok_or("no reply")?)?;
    assert_eq!(last["result"]["isError"], false, "{last}");

    let ended = machine.tramed_given(
        &["hook", "session-end"],
        r#"{"session_id":"abc","reason":"exit"}"#,
    )?;
    assert!(ended.status.success(), "{}", stderr(&ended));

    // All of it is on the server, under the agent's name.
    let store = HttpStore::new(server, 1).signed_in(&session);
    let run = store
        .run_for_session("abc")?
        .ok_or("no run on the server")?;
    assert_eq!(run.author(), &Actor::agent("claude-code")?);
    assert_eq!(run.ended(), Some("exit"));
    let intents = store.intents()?;
    assert_eq!(intents[0].title(), "From an agent");
    assert_eq!(intents[0].proposed_by(), &Actor::agent("claude-code")?);
    assert!(!intents[0].is_approved());
    Ok(())
}

/// Runs both hooks in `machine` and checks that neither fails, that the
/// starting session is told it is not recorded, and that it did not wait
/// long. Returns what the start hook said.
fn hooks_step_aside(machine: &Machine) -> Result<String, Failure> {
    let begun = Instant::now();
    let started = machine.tramed_given(&["hook", "session-start"], r#"{"session_id":"abc"}"#)?;
    let ended = machine.tramed_given(&["hook", "session-end"], r#"{"session_id":"abc"}"#)?;
    let waited = begun.elapsed();

    assert!(started.status.success() && ended.status.success());
    let said = stdout(&started);
    assert!(
        said.starts_with("Tramed: this session is not recorded: "),
        "{said}"
    );
    assert_eq!(said.trim_end(), stderr(&started).trim_end());
    assert!(stdout(&ended).is_empty());
    assert!(
        stderr(&ended).starts_with("Tramed: this session is not recorded: "),
        "{}",
        stderr(&ended)
    );
    assert!(waited < Duration::from_secs(10), "{waited:?}");
    Ok(said)
}

fn connected_to(address: &str, machine: &Machine) -> std::io::Result<()> {
    std::fs::write(
        machine.repo.path().join("tramed.toml"),
        format!("[server]\nurl = \"{address}\"\nproject = 1\n"),
    )
}

#[test]
fn a_hook_never_fails_a_session_when_the_server_cannot_be_reached() -> TestResult {
    // A port nothing listens on: bound, then released.
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    let machine = Machine::new("Ada Lovelace")?;
    connected_to(&format!("http://127.0.0.1:{port}"), &machine)?;
    // With a token, so that the network is what fails.
    std::fs::write(
        machine.credentials(),
        format!("[servers.\"http://127.0.0.1:{port}\"]\ntoken = \"tramed_token_x\"\n"),
    )?;
    let said = hooks_step_aside(&machine)?;
    assert!(said.contains("could not be reached"), "{said}");
    Ok(())
}

#[test]
fn a_hook_gives_up_on_a_server_that_accepts_and_never_answers() -> TestResult {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}", listener.local_addr()?);
    // Takes the connection, reads, and says nothing.
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.read(&mut [0_u8; 1024]);
            held.push(stream);
        }
    });
    let machine = Machine::new("Ada Lovelace")?;
    connected_to(&address, &machine)?;
    std::fs::write(
        machine.credentials(),
        format!("[servers.\"{address}\"]\ntoken = \"tramed_token_x\"\n"),
    )?;
    hooks_step_aside(&machine)?;
    Ok(())
}

#[test]
fn a_hook_never_fails_a_session_when_nobody_signed_in_or_the_token_was_ended() -> TestResult {
    let online = Online::start()?;
    let (ada, _, _) = ada_signed_in(&online)?;
    let server = online.address.as_str();
    assert!(
        ada.tramed(&["init", "--server", server, "--new", "engine"])?
            .status
            .success()
    );

    // A clone on a machine where nobody signed in.
    let fresh = Machine::new("Grace Hopper")?;
    std::fs::copy(
        ada.repo.path().join("tramed.toml"),
        fresh.repo.path().join("tramed.toml"),
    )?;
    let said = hooks_step_aside(&fresh)?;
    assert!(said.contains("Run `tramed login`"), "{said}");

    // Ada's token is ended on the server, and her machine still has it.
    online.remote().sign_out(&ada.token(&online)?)?;
    let said = hooks_step_aside(&ada)?;
    assert!(said.contains("Run `tramed login`"), "{said}");
    Ok(())
}

// --- Moving a local project to the server ------------------------------------

#[test]
fn a_project_started_on_this_machine_moves_to_the_server_with_its_history() -> TestResult {
    let online = Online::start()?;
    let (ada, session, organisation) = ada_signed_in(&online)?;
    let server = online.address.as_str();

    // Work recorded on this machine only, as Tramed itself was built.
    assert!(ada.tramed(&["init"])?.status.success());
    ada.tramed(&[
        "intent",
        "propose",
        "--title",
        "Local work",
        "--reason",
        "r",
    ])?;
    ada.tramed(&["intent", "criterion", "1", "It works"])?;
    ada.tramed(&["intent", "propose", "--title", "Second", "--reason", "r"])?;
    let database = ada.repo.path().join(".tramed/tramed.db");
    let (local_intent, local_author) = {
        let mut local = tramed_core::SqliteStore::open(&database)?;
        // A person approved it here, at a terminal.
        let approved = local.approve_intent(
            tramed_core::IntentId::new(1),
            &Actor::person("Ada Lovelace")?,
        )?;
        assert!(approved.is_approved());
        (approved.clone(), approved.proposed_by().clone())
    };

    let out = ada.tramed(&["init", "--server", server, "--new", "engine", "--import"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    assert!(said.contains("connected to project 1 \"engine\""), "{said}");
    assert!(said.contains("2 intents with 1 criteria"), "{said}");
    assert!(
        said.contains("Approvals are not moved. Approve again in the web app: intent 1."),
        "{said}"
    );
    assert!(said.contains(".tramed/ is kept"), "{said}");
    assert!(database.is_file());

    // On the server: the same intents, by the authors they had here, and
    // waiting for a person.
    let mut moved = HttpStore::new(server, 1).signed_in(&session);
    let intents = moved.intents()?;
    assert_eq!(intents.len(), 2);
    assert_eq!(intents[0].title(), "Local work");
    assert_eq!(intents[0].criteria(), local_intent.criteria());
    assert_eq!(intents[0].proposed_by(), &local_author);
    assert!(!intents[0].is_approved());
    assert!(
        moved
            .approve_intent(intents[0].id(), &Actor::person("ada")?)?
            .is_approved()
    );

    // The project says where it comes from.
    let listed = online.remote().projects(&session, organisation)?;
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].imported.as_ref().map(|import| import.by.as_str()),
        Some("ada")
    );

    // From now on the binary works on the server's project.
    let shown = stdout(&ada.tramed(&["intent", "list"])?);
    assert!(shown.contains("Local work"), "{shown}");
    ada.tramed(&["intent", "propose", "--title", "Third", "--reason", "r"])?;
    assert_eq!(moved.intents()?.len(), 3);
    Ok(())
}

#[test]
fn importing_needs_something_to_import_and_a_new_project() -> TestResult {
    let online = Online::start()?;
    let (ada, session, organisation) = ada_signed_in(&online)?;
    let server = online.address.as_str();

    // No local database: nothing is created on the server.
    let out = ada.tramed(&["init", "--server", server, "--new", "engine", "--import"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("there is nothing to import"),
        "{}",
        stderr(&out)
    );
    assert!(online.remote().projects(&session, organisation)?.is_empty());
    assert!(!ada.repo.path().join("tramed.toml").exists());

    // Into an existing project: not offered.
    let out = ada.tramed(&["init", "--server", server, "--project", "1", "--import"])?;
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));

    // Without `--import`, a local database stays where it is, and the
    // person is told how to move it instead.
    assert!(ada.tramed(&["init"])?.status.success());
    let out = ada.tramed(&["init", "--server", server, "--new", "engine"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("--new <name> --import"),
        "{}",
        stdout(&out)
    );
    assert!(
        online.remote().projects(&session, organisation)?[0]
            .imported
            .is_none()
    );
    Ok(())
}

// --- CI reports a test run ---------------------------------------------------

/// Commits a file in the machine's repository, on `main`, and returns the
/// commit.
fn commit_something(machine: &Machine) -> Result<String, Failure> {
    std::fs::write(machine.repo.path().join("file.txt"), "content")?;
    for args in [
        &["add", "-A"][..],
        &["commit", "-q", "-m", "work"],
        &["branch", "-M", "main"],
    ] {
        let out = Command::new("git")
            .args(args)
            .current_dir(machine.repo.path())
            .output()?;
        assert!(out.status.success(), "git {args:?}: {}", stderr(&out));
    }
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(machine.repo.path())
        .output()?;
    Ok(stdout(&out).trim().to_owned())
}

#[test]
fn ci_reports_a_test_run_and_the_proofs_are_played_again() -> TestResult {
    use tramed_core::{CommitSha, CriterionId, Evidence, Level, ProofProposal, Verdict};

    let online = Online::start()?;
    let (ada, _, _) = ada_signed_in(&online)?;
    let server = online.address.as_str();
    assert!(
        ada.tramed(&["init", "--server", server, "--new", "engine"])?
            .status
            .success()
    );
    ada.tramed(&["intent", "propose", "--title", "Store", "--reason", "r"])?;
    ada.tramed(&["intent", "criterion", "1", "What is written is kept"])?;
    let head = commit_something(&ada)?;

    // A session attached a proof that names its tests, some commits ago.
    let mut store = HttpStore::new(server, 1).signed_in(&ada.token(&online)?);
    store.attach_proof(ProofProposal {
        criterion: CriterionId::new(1),
        commit: CommitSha::parse(&"a".repeat(40))?,
        verdict: Verdict::Established,
        claimed_level: Level::T2,
        evidence: Evidence::Test {
            name: "store::tests::kept, read_back".into(),
        },
        covers: Vec::new(),
        author: Actor::agent("claude")?,
    })?;

    // CI ran the tests. What cargo printed, and what another tool wrote.
    let results = ada.repo.path().join("cargo-test.txt");
    std::fs::write(
        &results,
        "running 2 tests\ntest store::tests::kept ... ok\ntest other ... ok\n",
    )?;
    let junit = ada.repo.path().join("junit.xml");
    std::fs::write(
        &junit,
        r#"<testsuite><testcase classname="it" name="read_back"/></testsuite>"#,
    )?;
    let (results, junit) = (results.display().to_string(), junit.display().to_string());

    // The branch checked out is the project's main branch.
    let out = ada.tramed(&["ci", "report", "--cargo-test", &results, "--junit", &junit])?;
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    let short: String = head.chars().take(7).collect();
    assert!(
        said.contains(&format!("Reported 3 tests at {short} on main.")),
        "{said}"
    );
    assert!(
        said.contains("intent 1, criterion 1  Done · Tested"),
        "{said}"
    );

    let proofs = store.proofs_for(CriterionId::new(1))?;
    assert_eq!(proofs.len(), 2);
    assert_eq!(proofs[1].commit().as_str(), head);
    assert_eq!(proofs[1].author(), &Actor::integration("ci")?);
    assert_eq!(proofs[1].verdict(), Verdict::Established);
    let shown = stdout(&ada.tramed(&["intent", "show", "1"])?);
    assert!(
        shown.contains(&format!("Done · Tested at {short}")),
        "{shown}"
    );

    // A pull request breaks a test: it is told, and nothing is recorded.
    std::fs::write(&results, "test store::tests::kept ... FAILED\n")?;
    let out = ada
        .command(&["ci", "report", "--cargo-test", &results, "--junit", &junit])
        .env("GITHUB_HEAD_REF", "feat/faster")
        .env("GITHUB_REF_NAME", "12/merge")
        .stdin(Stdio::null())
        .output()?;
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    assert!(said.contains("on feat/faster."), "{said}");
    assert!(
        said.contains(
            "Only main decides the state of this project's criteria: nothing was recorded."
        ),
        "{said}"
    );
    assert!(said.contains("Broken: store::tests::kept failed"), "{said}");
    assert_eq!(store.proofs_for(CriterionId::new(1))?.len(), 2);

    // The same on main, at a commit CI names itself, is recorded.
    let later = "c".repeat(40);
    let out = ada.tramed(&[
        "ci",
        "report",
        "--cargo-test",
        &results,
        "--junit",
        &junit,
        "--branch",
        "main",
        "--commit",
        &later,
    ])?;
    assert!(out.status.success(), "{}", stderr(&out));
    let proofs = store.proofs_for(CriterionId::new(1))?;
    assert_eq!(proofs.len(), 3);
    assert_eq!(proofs[2].verdict(), Verdict::Broken);
    assert_eq!(proofs[2].commit().as_str(), later);
    Ok(())
}

#[test]
fn a_report_that_cannot_be_made_says_why_and_fails() -> TestResult {
    let online = Online::start()?;
    let (ada, _, _) = ada_signed_in(&online)?;
    let results = ada.repo.path().join("cargo-test.txt");
    std::fs::write(&results, "test a_test ... ok\n")?;
    let results = results.display().to_string();
    commit_something(&ada)?;

    let fails_saying = |out: Output, why: &str| {
        assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
        assert!(stderr(&out).contains(why), "{}", stderr(&out));
    };
    // Not connected to a server.
    fails_saying(
        ada.tramed(&["ci", "report", "--cargo-test", &results])?,
        "not connected to a server",
    );
    assert!(
        ada.tramed(&["init", "--server", &online.address, "--new", "engine"])?
            .status
            .success()
    );
    // No results, results that are not there, results with no test in them.
    fails_saying(ada.tramed(&["ci", "report"])?, "give the test results");
    fails_saying(
        ada.tramed(&["ci", "report", "--junit", "nowhere.xml"])?,
        "nowhere.xml",
    );
    let empty = ada.repo.path().join("empty.txt");
    std::fs::write(&empty, "Compiling\n")?;
    fails_saying(
        ada.tramed(&["ci", "report", "--cargo-test", &empty.display().to_string()])?,
        "no test was found",
    );
    // No token on this machine, as in a CI job whose secret is not set.
    std::fs::remove_file(ada.credentials())?;
    fails_saying(
        ada.tramed(&["ci", "report", "--cargo-test", &results])?,
        "Run `tramed login`",
    );
    Ok(())
}
