//! `tramed.toml`: what the repository says about its project.
//!
//! The file is committed. The `[server]` section names the online project
//! the repository is connected to, so that a teammate who clones it is
//! connected to the same one (decision 0005). It never holds a secret.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::CliError;

/// The file's name, at the repository root.
pub const FILE: &str = "tramed.toml";

/// The online project a repository is connected to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Link {
    /// The server's address.
    pub url: String,
    /// The project's number on that server.
    pub project: u64,
}

/// The parts of the file this version reads. The rest is left alone.
#[derive(Debug, Default, Deserialize)]
struct Config {
    server: Option<Link>,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The online project the repository at `root` is connected to, if any.
pub fn link(root: &Path) -> Result<Option<Link>, CliError> {
    let path = root.join(FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(&path)(e)),
    };
    let config: Config = toml::from_str(&text).map_err(|e| CliError::InvalidConfig {
        path,
        reason: e.message().to_owned(),
    })?;
    Ok(config.server)
}

/// Adds the `[server]` section to the file, creating the file from
/// `template` if there is none. What the file already says is kept as it
/// is, comments included.
pub fn write_link(root: &Path, template: &str, link: &Link) -> Result<(), CliError> {
    let path = root.join(FILE);
    let mut text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => template.to_owned(),
        Err(e) => return Err(io(&path)(e)),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n# The online project this repository is connected to. No secret here:\n\
         # each person signs in with `tramed login`.\n\
         [server]\nurl = {}\nproject = {}\n",
        toml::Value::String(link.url.clone()),
        link.project
    ));
    fs::write(&path, text).map_err(io(&path))
}
