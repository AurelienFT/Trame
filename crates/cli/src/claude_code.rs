//! Connecting a repository to Claude Code: the MCP server entry in
//! `.mcp.json` and the session hooks in `.claude/settings.json`.
//!
//! Both files may already exist and belong to the project. Tramed adds what
//! is missing, keeps everything else, and refuses to touch a file it cannot
//! read as JSON.

use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::error::CliError;

const MCP_FILE: &str = ".mcp.json";
const SETTINGS_FILE: &str = ".claude/settings.json";
const SERVER_NAME: &str = "tramed";

/// What `tramed claude-code install` did.
#[derive(Debug, PartialEq, Eq)]
pub struct InstallReport {
    /// The MCP server entry was added.
    pub added_server: bool,
    /// The session-start hook was added.
    pub added_start_hook: bool,
    /// The session-end hook was added.
    pub added_end_hook: bool,
}

impl fmt::Display for InstallReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !(self.added_server || self.added_start_hook || self.added_end_hook) {
            return writeln!(f, "Claude Code is already connected. Nothing changed.");
        }
        writeln!(f, "Connected this repository to Claude Code.")?;
        if self.added_server {
            writeln!(
                f,
                "  updated  {MCP_FILE} (added the `{SERVER_NAME}` server)"
            )?;
        }
        if self.added_start_hook || self.added_end_hook {
            writeln!(f, "  updated  {SETTINGS_FILE} (added the session hooks)")?;
        }
        writeln!(
            f,
            "Commit these files. Claude Code will ask you to approve the `{SERVER_NAME}` server \
             the next time you start it here."
        )
    }
}

fn invalid(path: &Path, reason: &str) -> CliError {
    CliError::InvalidConfig {
        path: path.to_owned(),
        reason: reason.to_owned(),
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Reads a JSON object from `path`. A missing or empty file is an empty
/// object.
fn read_object(path: &Path) -> Result<Map<String, Value>, CliError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io(path)(e)),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(invalid(path, "it does not hold a JSON object")),
        Err(e) => Err(invalid(path, &format!("it is not valid JSON ({e})"))),
    }
}

fn write_object(path: &Path, object: Map<String, Value>) -> Result<(), CliError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io(parent))?;
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(object))
        .map_err(|e| invalid(path, &e.to_string()))?;
    text.push('\n');
    fs::write(path, text).map_err(io(path))
}

/// The object stored under `key`, created if missing.
fn child<'a>(
    parent: &'a mut Map<String, Value>,
    key: &str,
    path: &Path,
) -> Result<&'a mut Map<String, Value>, CliError> {
    parent
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| invalid(path, &format!("`{key}` is not an object")))
}

/// Adds a command hook for `event` unless one running the same Tramed hook is
/// already there, whatever the path of the `tramed` command. Returns whether
/// it was added.
fn add_hook(
    hooks: &mut Map<String, Value>,
    event: &str,
    command: &str,
    subcommand: &str,
    path: &Path,
) -> Result<bool, CliError> {
    let suffix = format!("hook {subcommand}");
    let groups = hooks
        .entry(event)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| invalid(path, &format!("`hooks.{event}` is not a list")))?;
    let present = groups.iter().any(|group| {
        group["hooks"].as_array().is_some_and(|handlers| {
            handlers.iter().any(|h| {
                h["command"]
                    .as_str()
                    .is_some_and(|c| c.trim_end().ends_with(&suffix))
            })
        })
    });
    if present {
        return Ok(false);
    }
    groups.push(json!({
        "hooks": [{ "type": "command", "command": format!("{command} {suffix}") }]
    }));
    Ok(true)
}

/// Connects the repository at `root` to Claude Code. `command` is how to
/// run Tramed, normally `tramed`. Safe to run again.
pub fn install(root: &Path, command: &str) -> Result<InstallReport, CliError> {
    let mcp_path = root.join(MCP_FILE);
    let settings_path = root.join(SETTINGS_FILE);
    // Read both before writing either, so a bad file leaves nothing half done.
    let mut mcp = read_object(&mcp_path)?;
    let mut settings = read_object(&settings_path)?;

    let servers = child(&mut mcp, "mcpServers", &mcp_path)?;
    let added_server = !servers.contains_key(SERVER_NAME);
    if added_server {
        servers.insert(
            SERVER_NAME.to_owned(),
            json!({ "command": command, "args": ["mcp"] }),
        );
    }

    let hooks = child(&mut settings, "hooks", &settings_path)?;
    let added_start_hook = add_hook(
        hooks,
        "SessionStart",
        command,
        "session-start",
        &settings_path,
    )?;
    let added_end_hook = add_hook(hooks, "SessionEnd", command, "session-end", &settings_path)?;

    if added_server {
        write_object(&mcp_path, mcp)?;
    }
    if added_start_hook || added_end_hook {
        write_object(&settings_path, settings)?;
    }
    Ok(InstallReport {
        added_server,
        added_start_hook,
        added_end_hook,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::TempDir;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn read(path: &Path) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
    }

    #[test]
    fn install_writes_the_server_entry_and_both_hooks() -> TestResult {
        let dir = TempDir::new()?;
        let report = install(dir.path(), "tramed")?;
        assert_eq!(
            report,
            InstallReport {
                added_server: true,
                added_start_hook: true,
                added_end_hook: true
            }
        );
        assert_eq!(
            read(&dir.path().join(".mcp.json"))?,
            json!({ "mcpServers": { "tramed": { "command": "tramed", "args": ["mcp"] } } })
        );
        assert_eq!(
            read(&dir.path().join(".claude/settings.json"))?,
            json!({ "hooks": {
                "SessionStart": [{ "hooks": [{ "type": "command", "command": "tramed hook session-start" }] }],
                "SessionEnd": [{ "hooks": [{ "type": "command", "command": "tramed hook session-end" }] }]
            }})
        );
        assert!(report.to_string().contains("approve the `tramed` server"));
        Ok(())
    }

    #[test]
    fn installing_again_changes_nothing_even_with_another_command_path() -> TestResult {
        let dir = TempDir::new()?;
        install(dir.path(), "/opt/bin/tramed")?;
        let mcp = fs::read_to_string(dir.path().join(".mcp.json"))?;
        let settings = fs::read_to_string(dir.path().join(".claude/settings.json"))?;

        let again = install(dir.path(), "tramed")?;
        assert!(!again.added_server && !again.added_start_hook && !again.added_end_hook);
        assert!(again.to_string().contains("Nothing changed"));
        assert_eq!(fs::read_to_string(dir.path().join(".mcp.json"))?, mcp);
        assert_eq!(
            fs::read_to_string(dir.path().join(".claude/settings.json"))?,
            settings
        );
        Ok(())
    }

    #[test]
    fn what_is_already_in_the_files_is_kept() -> TestResult {
        let dir = TempDir::new()?;
        fs::create_dir_all(dir.path().join(".claude"))?;
        fs::write(
            dir.path().join(".mcp.json"),
            r#"{ "mcpServers": { "other": { "command": "other-server" } } }"#,
        )?;
        fs::write(
            dir.path().join(".claude/settings.json"),
            r#"{ "permissions": { "allow": ["Bash(cargo test:*)"] },
                 "hooks": { "SessionStart": [{ "hooks": [{ "type": "command", "command": "echo hi" }] }],
                            "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "check.sh" }] }] } }"#,
        )?;
        install(dir.path(), "tramed")?;

        let mcp = read(&dir.path().join(".mcp.json"))?;
        assert_eq!(mcp["mcpServers"]["other"]["command"], "other-server");
        assert_eq!(mcp["mcpServers"]["tramed"]["args"], json!(["mcp"]));

        let settings = read(&dir.path().join(".claude/settings.json"))?;
        assert_eq!(
            settings["permissions"]["allow"],
            json!(["Bash(cargo test:*)"])
        );
        assert_eq!(settings["hooks"]["PreToolUse"][0]["matcher"], "Bash");
        let start = settings["hooks"]["SessionStart"]
            .as_array()
            .ok_or("no list")?;
        assert_eq!(start.len(), 2);
        assert_eq!(start[0]["hooks"][0]["command"], "echo hi");
        assert_eq!(start[1]["hooks"][0]["command"], "tramed hook session-start");
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_be_read_as_json_is_left_untouched_and_nothing_is_written() -> TestResult {
        for (mcp, settings) in [
            ("{ not json", "{}"),
            ("{}", "[1, 2]"),
            (r#"{ "mcpServers": [] }"#, "{}"),
            ("{}", r#"{ "hooks": { "SessionStart": {} } }"#),
        ] {
            let dir = TempDir::new()?;
            fs::create_dir_all(dir.path().join(".claude"))?;
            fs::write(dir.path().join(".mcp.json"), mcp)?;
            fs::write(dir.path().join(".claude/settings.json"), settings)?;
            let refused = install(dir.path(), "tramed");
            assert!(
                matches!(refused, Err(CliError::InvalidConfig { .. })),
                "{mcp} / {settings}"
            );
            assert_eq!(fs::read_to_string(dir.path().join(".mcp.json"))?, mcp);
            assert_eq!(
                fs::read_to_string(dir.path().join(".claude/settings.json"))?,
                settings
            );
        }
        Ok(())
    }
}
