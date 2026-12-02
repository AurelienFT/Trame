//! Commit identifiers. Every proof is tied to exactly one commit.

use crate::Error;

/// A full commit SHA (SHA-1, 40 hex characters, or SHA-256, 64), stored in
/// lowercase. Abbreviated SHAs are refused: they can become ambiguous.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitSha(String);

impl CommitSha {
    /// Parses and normalises a full commit SHA.
    pub fn parse(value: &str) -> Result<Self, Error> {
        let value = value.trim();
        let valid_len = value.len() == 40 || value.len() == 64;
        if valid_len && value.chars().all(|c| c.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err(Error::InvalidCommitSha(value.to_owned()))
        }
    }

    /// The SHA in lowercase hex.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Its first seven characters, as people read and type a commit.
    pub fn short(&self) -> &str {
        self.0.get(..7).unwrap_or(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: &str = "93bf2ebc0a1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f";

    #[test]
    fn accepts_full_sha1_and_sha256_and_lowercases() -> Result<(), Error> {
        assert_eq!(CommitSha::parse(SHA1)?.as_str(), SHA1);
        assert_eq!(CommitSha::parse(&SHA1.to_uppercase())?.as_str(), SHA1);
        assert!(CommitSha::parse(&"a".repeat(64)).is_ok());
        Ok(())
    }

    #[test]
    fn the_short_form_is_the_first_seven_characters() -> Result<(), Error> {
        assert_eq!(CommitSha::parse(SHA1)?.short(), "93bf2eb");
        Ok(())
    }

    #[test]
    fn refuses_abbreviated_or_non_hex() {
        assert!(matches!(
            CommitSha::parse("93bf2eb"),
            Err(Error::InvalidCommitSha(_))
        ));
        assert!(matches!(
            CommitSha::parse(&"g".repeat(40)),
            Err(Error::InvalidCommitSha(_))
        ));
        assert!(matches!(
            CommitSha::parse(""),
            Err(Error::InvalidCommitSha(_))
        ));
    }
}
