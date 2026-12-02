//! Where the binary keeps the tokens it got from `tramed login`.
//!
//! One file per person, outside any repository:
//! `$XDG_CONFIG_HOME/tramed/credentials.toml`, or
//! `~/.config/tramed/credentials.toml`. It is readable by its owner only.
//! `TRAMED_CONFIG_DIR` names another directory.
//!
//! `TRAMED_TOKEN`, when set, is used instead of the file, for machines where
//! nobody can sign in by hand.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CliError;

const FILE: &str = "credentials.toml";
const HEADER: &str = "\
# Written by `tramed login`. Whoever reads this file can act for you on the
# servers it names: keep it to yourself and never commit it.
";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Credentials {
    #[serde(default)]
    servers: BTreeMap<String, Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    token: String,
}

/// A server's address as tokens are filed under it.
pub fn address(server: &str) -> String {
    server.trim().trim_end_matches('/').to_owned()
}

fn directory() -> Result<PathBuf, CliError> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(dir) = set("TRAMED_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = set("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(dir).join("tramed"));
    }
    if let Some(home) = set("HOME") {
        return Ok(PathBuf::from(home).join(".config").join("tramed"));
    }
    if let Some(dir) = set("APPDATA") {
        return Ok(PathBuf::from(dir).join("tramed"));
    }
    Err(CliError::NoHome)
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

fn load(path: &Path) -> Result<Credentials, CliError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Credentials::default()),
        Err(e) => return Err(io(path)(e)),
    };
    toml::from_str(&text).map_err(|e| CliError::InvalidConfig {
        path: path.to_owned(),
        reason: e.message().to_owned(),
    })
}

fn store(path: &Path, credentials: &Credentials) -> Result<(), CliError> {
    let body = toml::to_string(credentials).map_err(|e| CliError::InvalidConfig {
        path: path.to_owned(),
        reason: e.to_string(),
    })?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io(dir))?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Only for a file created now; one that exists is fixed below.
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(io(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(io(path))?;
    }
    file.write_all(format!("{HEADER}\n{body}").as_bytes())
        .map_err(io(path))
}

/// The token to use on `server`, if the person signed in to it.
pub fn token_for(server: &str) -> Result<Option<String>, CliError> {
    if let Some(token) = std::env::var("TRAMED_TOKEN")
        .ok()
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
    {
        return Ok(Some(token));
    }
    let mut credentials = load(&directory()?.join(FILE))?;
    Ok(credentials
        .servers
        .remove(&address(server))
        .map(|entry| entry.token))
}

/// Keeps `token` for `server`, replacing the one there was.
pub fn save(server: &str, token: &str) -> Result<PathBuf, CliError> {
    let path = directory()?.join(FILE);
    let mut credentials = load(&path)?;
    credentials.servers.insert(
        address(server),
        Entry {
            token: token.to_owned(),
        },
    );
    store(&path, &credentials)?;
    Ok(path)
}

/// Forgets the token kept for `server`. Returns it, if there was one.
pub fn forget(server: &str) -> Result<Option<String>, CliError> {
    let path = directory()?.join(FILE);
    let mut credentials = load(&path)?;
    let Some(entry) = credentials.servers.remove(&address(server)) else {
        return Ok(None);
    };
    store(&path, &credentials)?;
    Ok(Some(entry.token))
}
