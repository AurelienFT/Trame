//! What Trame needs from git, by running the `git` command: the current
//! commit, who the person is, and what changed since a proof's commit.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use trame_core::{Actor, Changes, CommitSha, History, RepoPath};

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

impl History for Git {
    /// What changed between `from` and the working tree as it is now, which
    /// includes edits that are not committed: a proof does not vouch for
    /// files that were edited since, committed or not.
    fn changes(&self, from: &CommitSha, to: &CommitSha) -> Changes {
        let is_ancestor = self
            .run(&["merge-base", "--is-ancestor", from.as_str(), to.as_str()])
            .is_ok_and(|out| out.status.success());
        if !is_ancestor {
            return Changes::Unknown;
        }
        // Tracked files that differ from `from`, renames shown as both names.
        let tracked = self.list(&[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            from.as_str(),
            "--",
        ]);
        let untracked = self.list(&["ls-files", "--others", "--exclude-standard", "-z"]);
        let (Some(mut names), Some(untracked)) = (tracked, untracked) else {
            return Changes::Unknown;
        };
        names.extend(untracked);
        let mut files = Vec::with_capacity(names.len());
        for name in &names {
            match RepoPath::parse(name) {
                Ok(path) => files.push(path),
                Err(_) => return Changes::Unknown,
            }
        }
        if files.is_empty() {
            Changes::None
        } else {
            Changes::Files(files)
        }
    }
}

impl trame_mcp::Repository for Git {
    fn head(&self) -> Result<Option<CommitSha>, String> {
        Git::head(self).map_err(|e| e.to_string())
    }

    fn branch(&self) -> Option<String> {
        let out = self.run(&["branch", "--show-current"]).ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (out.status.success() && !name.is_empty()).then_some(name)
    }
}

/// Used when the repository has no commit: nothing can be related to it.
#[derive(Debug)]
pub struct NoHistory;

impl History for NoHistory {
    fn changes(&self, _from: &CommitSha, _to: &CommitSha) -> Changes {
        Changes::Unknown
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

    fn paths(changes: Changes) -> Vec<String> {
        match changes {
            Changes::Files(files) => files.iter().map(|f| f.as_str().to_owned()).collect(),
            other => vec![format!("{other:?}")],
        }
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
    fn nothing_changed_at_the_same_commit_with_a_clean_tree() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("a.txt", "1")?;
        let head = repo.commit("first")?;
        assert_eq!(repo.git.changes(&head, &head), Changes::None);
        Ok(())
    }

    #[test]
    fn committed_changes_since_a_commit_are_listed() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("src/a.rs", "1")?;
        repo.write("src/b.rs", "1")?;
        let first = repo.commit("first")?;
        repo.write("src/a.rs", "2")?;
        repo.write("docs/new.md", "x")?;
        let second = repo.commit("second")?;
        let mut changed = paths(repo.git.changes(&first, &second));
        changed.sort();
        assert_eq!(changed, ["docs/new.md", "src/a.rs"]);
        Ok(())
    }

    #[test]
    fn uncommitted_and_untracked_edits_count_as_changes() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("src/a.rs", "1")?;
        let head = repo.commit("first")?;
        repo.write("src/a.rs", "edited, not committed")?;
        repo.write("scratch.txt", "untracked")?;
        let mut changed = paths(repo.git.changes(&head, &head));
        changed.sort();
        assert_eq!(changed, ["scratch.txt", "src/a.rs"]);
        Ok(())
    }

    #[test]
    fn a_rename_lists_both_the_old_and_the_new_name() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write(
            "old.rs",
            "same content, long enough to be detected as a rename\n",
        )?;
        let first = repo.commit("first")?;
        repo.ok(&["mv", "old.rs", "new.rs"])?;
        let second = repo.commit("rename")?;
        let mut changed = paths(repo.git.changes(&first, &second));
        changed.sort();
        assert_eq!(changed, ["new.rs", "old.rs"]);
        Ok(())
    }

    #[test]
    fn a_commit_that_is_not_an_ancestor_or_does_not_exist_is_unknown() -> TestResult {
        let repo = TestRepo::new()?;
        repo.write("a.txt", "1")?;
        let base = repo.commit("base")?;
        repo.ok(&["switch", "-q", "-c", "side"])?;
        repo.write("side.txt", "1")?;
        let side = repo.commit("side")?;
        repo.ok(&["switch", "-q", "-"])?;
        repo.write("main.txt", "1")?;
        let main = repo.commit("main")?;

        assert_eq!(repo.git.changes(&side, &main), Changes::Unknown);
        assert_ne!(repo.git.changes(&base, &main), Changes::Unknown);
        let missing = CommitSha::parse(&"0".repeat(40))?;
        assert_eq!(repo.git.changes(&missing, &main), Changes::Unknown);
        Ok(())
    }
}
