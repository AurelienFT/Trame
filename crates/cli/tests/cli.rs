//! Runs the real `trame` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("trame-bin-{}-{n}", std::process::id()));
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

fn trame(dir: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(args)
        .current_dir(dir)
        .output()
}

#[test]
fn init_in_a_real_git_repository_succeeds_and_git_ignores_the_state() -> TestResult {
    let dir = TempDir::new()?;
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
    };
    assert!(
        git(&["init", "-q"])?.status.success(),
        "git must be installed"
    );

    let out = trame(dir.path(), &["init"])?;
    let stdout = String::from_utf8(out.stdout)?;
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("Trame is set up in"), "{stdout}");
    assert!(out.stderr.is_empty());

    // git sees the config and .gitignore, not the database.
    let status = String::from_utf8(git(&["status", "--porcelain", "-uall"])?.stdout)?;
    assert!(status.contains("trame.toml"), "{status}");
    assert!(status.contains(".gitignore"), "{status}");
    assert!(!status.contains(".trame/"), "{status}");

    let again = trame(dir.path(), &["init"])?;
    assert!(again.status.success());
    assert!(String::from_utf8(again.stdout)?.contains("Nothing changed"));
    Ok(())
}

#[test]
fn init_outside_a_git_repository_fails_with_a_plain_message() -> TestResult {
    let dir = TempDir::new()?;
    let out = trame(dir.path(), &["init"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr)?;
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("not inside a git repository"), "{stderr}");
    assert!(stderr.contains("git init"), "{stderr}");
    Ok(())
}

#[test]
fn version_and_help_work() -> TestResult {
    let dir = TempDir::new()?;
    let version = trame(dir.path(), &["--version"])?;
    assert!(version.status.success());
    assert!(String::from_utf8(version.stdout)?.starts_with("trame "));

    let help = String::from_utf8(trame(dir.path(), &["--help"])?.stdout)?;
    assert!(help.contains("Ship what you meant"), "{help}");
    assert!(help.contains("init"), "{help}");
    Ok(())
}

#[test]
fn an_unknown_command_is_refused() -> TestResult {
    let dir = TempDir::new()?;
    let out = trame(dir.path(), &["frobnicate"])?;
    assert!(!out.status.success());
    Ok(())
}

/// A real repository with Trame set up and a git identity.
fn project() -> Result<TempDir, Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    for args in [
        &["init", "-q"][..],
        &["config", "user.name", "Ada"],
        &["config", "user.email", "ada@example.invalid"],
        &["config", "commit.gpgsign", "false"],
    ] {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()?;
        assert!(out.status.success(), "git {args:?}");
    }
    assert!(trame(dir.path(), &["init"])?.status.success());
    Ok(dir)
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn an_intent_can_be_proposed_listed_shown_and_validated_by_hand() -> TestResult {
    let dir = project()?;
    let p = dir.path();

    let out = trame(
        p,
        &[
            "intent",
            "propose",
            "--title",
            "List intents",
            "--reason",
            "Visibility",
        ],
    )?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).starts_with("Proposed intent 1: List intents"));

    let out = trame(p, &["intent", "criterion", "1", "Lists every intent"])?;
    assert_eq!(stdout(&out), "Added criterion 1 to intent 1.\n");

    let out = trame(p, &["intent", "list"])?;
    assert!(
        stdout(&out).contains(" 1  Needs approval  0 of 1 done  List intents"),
        "{}",
        stdout(&out)
    );

    let out = trame(p, &["intent", "show", "1"])?;
    let text = stdout(&out);
    assert!(out.status.success());
    assert!(text.contains("Proposed by: Ada\n"), "{text}");
    assert!(text.contains("To do · No proof yet."), "{text}");

    let out = trame(p, &["intent", "validate", "1"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("is not done: it needs a person's approval."));
    assert!(out.stderr.is_empty());
    Ok(())
}

#[test]
fn approval_is_refused_without_a_terminal_and_nothing_is_recorded() -> TestResult {
    let dir = project()?;
    let p = dir.path();
    trame(p, &["intent", "propose", "--title", "t", "--reason", "r"])?;
    trame(p, &["intent", "criterion", "1", "c"])?;

    // The test harness gives the child no terminal, like an agent's shell.
    let out = trame(p, &["intent", "approve", "1"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("only a person can approve an intent"),
        "{}",
        stderr(&out)
    );
    assert!(stdout(&trame(p, &["intent", "show", "1"])?).contains("Needs a person's approval"));
    Ok(())
}

#[test]
fn intent_commands_ask_for_init_first_and_report_unknown_intents() -> TestResult {
    let dir = TempDir::new()?;
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .output()?
            .status
            .success()
    );
    let out = trame(dir.path(), &["intent", "list"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("Run `trame init` first."),
        "{}",
        stderr(&out)
    );

    assert!(trame(dir.path(), &["init"])?.status.success());
    assert!(stdout(&trame(dir.path(), &["intent", "list"])?).starts_with("No intents yet."));
    let out = trame(dir.path(), &["intent", "show", "9"])?;
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stderr(&out), "error: no intent with id 9\n");
    Ok(())
}

#[test]
fn proposing_without_a_git_identity_explains_how_to_set_one() -> TestResult {
    let dir = TempDir::new()?;
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .output()?
            .status
            .success()
    );
    assert!(trame(dir.path(), &["init"])?.status.success());
    // Ignore any identity configured on this machine.
    let out = Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(["intent", "propose", "--title", "t", "--reason", "r"])
        .current_dir(dir.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("git config user.name"),
        "{}",
        stderr(&out)
    );
    Ok(())
}

#[test]
fn the_mcp_server_speaks_over_stdio_and_writes_to_the_project() -> TestResult {
    use std::io::Write;
    use std::process::Stdio;

    let dir = project()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_trame"))
        .arg("mcp")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        for line in [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"create_intent","arguments":{"title":"From an agent","reason":"Test","criteria":["It works"]}}}"#,
        ] {
            writeln!(stdin, "{line}")?;
        }
        // Dropping stdin ends the input, and the server exits.
    }
    let out = child.wait_with_output()?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out.stderr.is_empty(), "{}", stderr(&out));

    let text = stdout(&out);
    let replies: Vec<serde_json::Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(replies.len(), 3, "{text}");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "trame");
    assert_eq!(
        replies[1]["result"]["tools"].as_array().map(Vec::len),
        Some(7)
    );
    assert_eq!(replies[2]["result"]["isError"], false);

    // The person sees it from the CLI, recorded as the agent's.
    let shown = stdout(&trame(dir.path(), &["intent", "show", "1"])?);
    assert!(shown.contains("Intent 1: From an agent"), "{shown}");
    assert!(
        shown.contains("Proposed by: claude-code (agent)"),
        "{shown}"
    );
    assert!(shown.contains("Needs a person's approval"), "{shown}");
    Ok(())
}

#[test]
fn the_mcp_server_asks_for_init_first() -> TestResult {
    let dir = TempDir::new()?;
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .output()?
            .status
            .success()
    );
    let out = trame(dir.path(), &["mcp"])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "nothing but protocol may go to stdout"
    );
    assert!(
        stderr(&out).contains("Run `trame init` first."),
        "{}",
        stderr(&out)
    );
    Ok(())
}

/// Runs `trame mcp` in `dir`, sends the handshake then one `tools/call` per
/// entry, and returns the text of each tool result with its error flag.
fn agent_calls(
    dir: &Path,
    calls: &[(&str, serde_json::Value)],
) -> Result<Vec<(String, bool)>, Box<dyn std::error::Error>> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_trame"))
        .arg("mcp")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2025-06-18","clientInfo":{{"name":"claude-code"}}}}}}"#
        )?;
        for (n, (name, arguments)) in calls.iter().enumerate() {
            let request = serde_json::json!({
                "jsonrpc": "2.0", "id": n + 1, "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            });
            writeln!(stdin, "{request}")?;
        }
    }
    let out = child.wait_with_output()?;
    assert!(out.status.success(), "{}", stderr(&out));
    let mut results = Vec::new();
    for line in stdout(&out).lines().skip(1) {
        let reply: serde_json::Value = serde_json::from_str(line)?;
        let result = &reply["result"];
        results.push((
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            result["isError"] == true,
        ));
    }
    Ok(results)
}

#[test]
fn the_whole_loop_from_an_agents_proof_to_what_the_person_sees() -> TestResult {
    let dir = project()?;
    let p = dir.path();
    let git = |args: &[&str]| -> TestResult {
        let out = Command::new("git").args(args).current_dir(p).output()?;
        assert!(out.status.success(), "git {args:?}: {}", stderr(&out));
        Ok(())
    };
    std::fs::create_dir_all(p.join("src"))?;
    std::fs::write(p.join("src/list.rs"), "v1")?;

    // The agent proposes, starts a run, and tries to prove before committing.
    let early = agent_calls(
        p,
        &[
            (
                "create_intent",
                serde_json::json!({ "title": "List intents", "reason": "Visibility", "criteria": ["Lists every intent"] }),
            ),
            ("start_run", serde_json::json!({ "intent": 1 })),
            (
                "attach_proof",
                serde_json::json!({ "criterion": 1, "verdict": "done", "evidence": "test", "detail": "cargo test list", "covers": ["src"] }),
            ),
        ],
    )?;
    assert!(!early[0].1 && !early[1].1, "{early:?}");
    assert!(
        early[2].1,
        "a proof before any commit must be refused: {early:?}"
    );
    assert!(early[2].0.contains("There is no commit yet"), "{early:?}");

    // Once the work is committed, the proof is accepted.
    git(&["add", "-A"])?;
    git(&["commit", "-q", "-m", "list intents"])?;
    let proved = agent_calls(
        p,
        &[(
            "attach_proof",
            serde_json::json!({ "criterion": 1, "verdict": "done", "evidence": "test", "detail": "cargo test list", "covers": ["src"] }),
        )],
    )?;
    assert!(!proved[0].1, "{proved:?}");
    assert!(proved[0].0.ends_with("Done · Tested."), "{proved:?}");

    // The person sees it, and sees that their approval is still missing.
    let shown = stdout(&trame(p, &["intent", "show", "1"])?);
    assert!(shown.contains("Criteria (1 of 1 done)"), "{shown}");
    assert!(shown.contains("Done · Tested"), "{shown}");
    let validated = trame(p, &["intent", "validate", "1"])?;
    assert_eq!(validated.status.code(), Some(1));
    assert!(stdout(&validated).contains("it needs a person's approval"));

    // An edit to a file the proof depends on reopens the criterion, and the
    // agent is told the same thing through its own tools.
    std::fs::write(p.join("src/list.rs"), "v2")?;
    let shown = stdout(&trame(p, &["intent", "show", "1"])?);
    assert!(
        shown.contains("To do · Changed since the last proof: src/list.rs."),
        "{shown}"
    );
    let memory = agent_calls(p, &[("read_memory", serde_json::json!({}))])?;
    assert!(
        memory[0]
            .0
            .contains("[To do · Changed since the last proof: src/list.rs.]"),
        "{}",
        memory[0].0
    );
    Ok(())
}

fn hook(dir: &Path, event: &str, input: &str) -> Result<Output, Box<dyn std::error::Error>> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(["hook", event])
        .current_dir(dir)
        .env_remove("CLAUDE_PROJECT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // A hook that has nothing to do exits without reading its input, so the
    // write can find the pipe already closed. That is not a failure.
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    match stdin.write_all(input.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(e.into()),
        _ => {}
    }
    drop(stdin);
    Ok(child.wait_with_output()?)
}

#[test]
fn session_hooks_turn_a_session_into_a_run_that_the_agent_can_use() -> TestResult {
    let dir = project()?;
    let p = dir.path();
    let started = hook(
        p,
        "session-start",
        r#"{"session_id":"s-1","transcript_path":"/x","cwd":"/x","hook_event_name":"SessionStart","source":"startup"}"#,
    )?;
    assert!(started.status.success());
    assert!(started.stderr.is_empty(), "{}", stderr(&started));
    assert!(
        stdout(&started).starts_with("Trame: this session is recorded as run 1."),
        "{}",
        stdout(&started)
    );

    // The agent uses the run number it was given.
    let calls = agent_calls(
        p,
        &[
            (
                "create_intent",
                serde_json::json!({ "title": "t", "reason": "r" }),
            ),
            ("start_run", serde_json::json!({ "intent": 1, "run": 1 })),
        ],
    )?;
    assert!(calls.iter().all(|(_, is_error)| !is_error), "{calls:?}");

    let ended = hook(
        p,
        "session-end",
        r#"{"session_id":"s-1","hook_event_name":"SessionEnd","reason":"other"}"#,
    )?;
    assert!(ended.status.success());
    assert!(ended.stdout.is_empty() && ended.stderr.is_empty());

    // Resuming the session picks the same run up, still tied to its intent.
    let resumed = hook(
        p,
        "session-start",
        r#"{"session_id":"s-1","source":"resume"}"#,
    )?;
    assert_eq!(
        stdout(&resumed),
        "Trame: this session continues as run 1. It is working on intent 1.\n"
    );
    Ok(())
}

#[test]
fn hooks_never_fail_the_session() -> TestResult {
    // Outside a git repository, and in one where Trame is not set up.
    let nowhere = TempDir::new()?;
    let bare = TempDir::new()?;
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(bare.path())
            .output()?
            .status
            .success()
    );
    for dir in [nowhere.path(), bare.path()] {
        for event in ["session-start", "session-end"] {
            let out = hook(dir, event, r#"{"session_id":"s"}"#)?;
            assert!(out.status.success(), "{event}");
            assert!(
                out.stdout.is_empty() && out.stderr.is_empty(),
                "{event}: {}",
                stderr(&out)
            );
        }
    }
    // Garbage or empty input in a real project.
    let dir = project()?;
    for input in ["", "not json", "[]", "{}"] {
        let out = hook(dir.path(), "session-start", input)?;
        assert!(out.status.success(), "{input:?}");
        assert!(out.stdout.is_empty(), "{input:?}: {}", stdout(&out));
    }
    Ok(())
}

#[test]
fn claude_code_install_writes_the_configuration_once() -> TestResult {
    let dir = project()?;
    let out = trame(dir.path(), &["claude-code", "install"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Connected this repository to Claude Code."),
        "{}",
        stdout(&out)
    );

    let mcp: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(".mcp.json"))?)?;
    assert_eq!(mcp["mcpServers"]["trame"]["command"], "trame");
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        dir.path().join(".claude/settings.json"),
    )?)?;
    assert_eq!(
        settings["hooks"]["SessionEnd"][0]["hooks"][0]["command"],
        "trame hook session-end"
    );

    let again = trame(dir.path(), &["claude-code", "install"])?;
    assert!(
        stdout(&again).contains("Nothing changed"),
        "{}",
        stdout(&again)
    );

    // The hook command is hidden from the help: it is not for people.
    let help = stdout(&trame(dir.path(), &["--help"])?);
    assert!(help.contains("claude-code"), "{help}");
    assert!(!help.contains("hook"), "{help}");
    Ok(())
}

#[test]
fn a_chore_can_be_proposed_by_hand_and_not_together_with_fix() -> TestResult {
    let dir = project()?;
    let p = dir.path();
    let out = trame(
        p,
        &[
            "intent",
            "propose",
            "--title",
            "Rename helpers",
            "--reason",
            "Clearer",
            "--chore",
        ],
    )?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&trame(p, &["intent", "show", "1"])?).contains("Kind:        Chore"));

    let both = trame(
        p,
        &[
            "intent", "propose", "--title", "t", "--reason", "r", "--chore", "--fix",
        ],
    )?;
    assert!(!both.status.success());
    assert!(
        stdout(&trame(p, &["intent", "list"])?).lines().count() == 2,
        "only one intent"
    );
    Ok(())
}
