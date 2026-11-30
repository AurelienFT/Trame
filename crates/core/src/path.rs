//! Paths inside the repository, as git names them.

use crate::Error;

/// A file or directory, relative to the repository root, with `/` as the
/// separator. Never absolute, never escaping the repository.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath(String);

impl RepoPath {
    /// Parses a repository path. A trailing `/` is accepted and dropped.
    pub fn parse(value: &str) -> Result<Self, Error> {
        let trimmed = value.trim();
        let path = trimmed.strip_suffix('/').unwrap_or(trimmed);
        let valid = !path.is_empty()
            && !path.contains('\\')
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if valid {
            Ok(Self(path.to_owned()))
        } else {
            Err(Error::InvalidPath(value.to_owned()))
        }
    }

    /// The path, without a trailing `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `other` is this path or lies inside it, when this path is a
    /// directory. `crates/core` covers `crates/core/src/lib.rs` but not
    /// `crates/core-utils/lib.rs`.
    pub fn covers(&self, other: &RepoPath) -> bool {
        match other.0.strip_prefix(self.0.as_str()) {
            Some(rest) => rest.is_empty() || rest.starts_with('/'),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<RepoPath, Error> {
        RepoPath::parse(s)
    }

    #[test]
    fn accepts_relative_paths_and_drops_a_trailing_slash() -> Result<(), Error> {
        assert_eq!(
            p("crates/core/src/lib.rs")?.as_str(),
            "crates/core/src/lib.rs"
        );
        assert_eq!(p(" crates/core/ ")?.as_str(), "crates/core");
        assert_eq!(p("README.md")?.as_str(), "README.md");
        Ok(())
    }

    #[test]
    fn refuses_absolute_escaping_or_malformed_paths() {
        for bad in [
            "",
            " ",
            "/",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "./a",
            "a\\b",
        ] {
            assert_eq!(p(bad), Err(Error::InvalidPath(bad.to_owned())), "{bad:?}");
        }
    }

    #[test]
    fn a_path_covers_itself_and_what_is_inside_it() -> Result<(), Error> {
        let dir = p("crates/core")?;
        assert!(dir.covers(&p("crates/core")?));
        assert!(dir.covers(&p("crates/core/src/lib.rs")?));
        assert!(!dir.covers(&p("crates/core-utils/lib.rs")?));
        assert!(!dir.covers(&p("crates")?));
        assert!(!p("a/b.rs")?.covers(&p("a/c.rs")?));
        Ok(())
    }
}
