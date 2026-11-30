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
