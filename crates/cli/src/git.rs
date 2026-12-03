//! What Tramed needs from git, by running the `git` command: the current
//! commit, who the person is, and which files have changes not committed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tramed_core::{Actor, CommitSha, RepoPath};

use crate::error::CliError;

/// A git repository on this machine.
#[derive(Debug)]
pub struct Git {
    root: PathBuf,
}

impl Git {
    /// The repository whose root is `root`.
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    fn run(&self, args: &[&str]) -> Result<Output, CliError> {
        Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .output()
            .map_err(|source| CliError::Git(format!("could not run git: {source}")))
    }

    /// Lines of output of a git command that must succeed, split on NUL.
    fn list(&self, args: &[&str]) -> Option<Vec<String>> {
        let out = self.run(args).ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8(out.stdout).ok()?;
        Some(
            text.split('\0')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    /// The commit currently checked out. `None` in a repository that has no
    /// commit yet.
    pub fn head(&self) -> Result<Option<CommitSha>, CliError> {
        let out = self.run(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if !out.status.success() {
            return Ok(None);
        }
        let sha = String::from_utf8_lossy(&out.stdout);
        CommitSha::parse(&sha)
            .map(Some)
            .map_err(|e| CliError::Git(e.to_string()))
    }

    /// The branch checked out. `None` when a commit is checked out on its
    /// own, as CI does.
    pub fn branch(&self) -> Result<Option<String>, CliError> {
        let out = self.run(&["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((out.status.success() && !name.is_empty()).then_some(name))
    }

    /// The person at the keyboard, from `git config user.name`.
    pub fn person(&self) -> Result<Actor, CliError> {
        let out = self.run(&["config", "user.name"])?;
        let name = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || name.trim().is_empty() {
            return Err(CliError::NoIdentity);
        }
        Actor::person(name.trim()).map_err(|_| CliError::NoIdentity)
    }
}

impl tramed_mcp::Repository for Git {
    fn head(&self) -> Result<Option<CommitSha>, String> {
        Git::head(self).map_err(|e| e.to_string())
    }

    fn branch(&self) -> Option<String> {
        let out = self.run(&["branch", "--show-current"]).ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (out.status.success() && !name.is_empty()).then_some(name)
    }

    /// Tracked files that differ from the current commit, and files git
    /// does not track yet. A rename shows as both names.
    fn uncommitted(&self) -> Result<Vec<RepoPath>, String> {
        let unreadable = || "the repository's state could not be read".to_owned();
        let tracked = self.list(&["diff", "--name-only", "--no-renames", "-z", "HEAD", "--"]);
        let untracked = self.list(&["ls-files", "--others", "--exclude-standard", "-z"]);
        let (Some(mut names), Some(untracked)) = (tracked, untracked) else {
            return Err(unreadable());
        };
        names.extend(untracked);
        names
            .iter()
            .map(|name| RepoPath::parse(name).map_err(|_| unreadable()))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use super::*;
    use crate::project::tests::TempDir;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A real repository in a temporary directory, with an identity set.
    pub(crate) struct TestRepo {
        pub(crate) dir: TempDir,
        pub(crate) git: Git,
    }

    impl TestRepo {
        pub(crate) fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let dir = TempDir::new()?;
            let git = Git::new(dir.path());
            let repo = Self { dir, git };
            repo.ok(&["init", "-q"])?;
            repo.ok(&["config", "user.name", "Ada"])?;
            repo.ok(&["config", "user.email", "ada@example.invalid"])?;
            repo.ok(&["config", "commit.gpgsign", "false"])?;
            Ok(repo)
        }

        pub(crate) fn ok(&self, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
            let out = self.git.run(args)?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into())
            }
        }

        pub(crate) fn write(&self, path: &str, text: &str) -> std::io::Result<()> {
            let full = self.dir.path().join(path);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(full, text)
        }

        /// Commits everything and returns the new commit.
        pub(crate) fn commit(
            &self,
            message: &str,
        ) -> Result<CommitSha, Box<dyn std::error::Error>> {
            self.ok(&["add", "-A"])?;
            self.ok(&["commit", "-q", "--allow-empty", "-m", message])?;
            self.git
                .head()?
                .ok_or_else(|| "no HEAD after commit".into())
        }
    }

    fn uncommitted(repo: &TestRepo) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        use tramed_mcp::Repository as _;
        let mut files: Vec<String> = repo
            .git
            .uncommitted()?
            .iter()
            .map(|f| f.as_str().to_owned())
            .collect();
        files.sort();
        Ok(files)
    }

    #[test]
    fn head_is_none_before_the_first_commit_then_the_commit() -> TestResult {
        let repo = TestRepo::new()?;
        assert_eq!(repo.git.head()?, None);
        repo.write("a.txt", "1")?;
        let first = repo.commit("first")?;
        assert_eq!(repo.git.head()?, Some(first));
        Ok(())
    }

    #[test]
    fn the_person_comes_from_git_config() -> TestResult {
        let repo = TestRepo::new()?;
        assert_eq!(repo.git.person()?, Actor::person("Ada")?);
        Ok(())
    }

    #[test]
    fn a_clean_tree_has_nothing_uncommitted() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("a.txt", "1")?;
        repo.commit("first")?;
        assert!(uncommitted(&repo)?.is_empty());
        Ok(())
    }

    #[test]
    fn edited_and_untracked_files_are_uncommitted() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("src/a.rs", "1")?;
        repo.write("src/b.rs", "1")?;
        repo.commit("first")?;
        repo.write("src/a.rs", "edited, not committed")?;
        repo.write("scratch.txt", "untracked")?;
        assert_eq!(uncommitted(&repo)?, ["scratch.txt", "src/a.rs"]);
        Ok(())
    }

    #[test]
    fn a_rename_not_committed_lists_both_names() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write(
            "old.rs",
            "same content, long enough to be detected as a rename\n",
        )?;
        repo.commit("first")?;
        repo.ok(&["mv", "old.rs", "new.rs"])?;
        assert_eq!(uncommitted(&repo)?, ["new.rs", "old.rs"]);
        Ok(())
    }
}
