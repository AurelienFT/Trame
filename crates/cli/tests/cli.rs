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
