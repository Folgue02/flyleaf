//! Connecting Flyleaf to AI assistant apps, so they can read books.
//!
//! Assistants that support the Model Context Protocol start helper programs
//! listed in their settings file. "Connecting" adds one entry there that runs
//! this same program as `flyleaf mcp`; "disconnecting" removes that entry again.
//! Nothing else is installed and nothing runs unless the assistant starts it.

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::i18n::t;

/// The name of our entry in the assistant's list of connected tools.
const ENTRY: &str = "flyleaf";

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    /// Claude Desktop's settings folder does not exist on this computer.
    NotInstalled,
    Disconnected,
    Connected,
    /// Connected, but to a copy of Flyleaf somewhere else (moved or updated).
    Stale,
}

fn claude_dir() -> Option<PathBuf> {
    // ~/.config/Claude, ~/Library/Application Support/Claude, %APPDATA%\Claude
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("Claude"))
}

fn config_path() -> Option<PathBuf> {
    claude_dir().map(|dir| dir.join("claude_desktop_config.json"))
}

fn this_program() -> Result<String> {
    let exe = std::env::current_exe().context(t("could not find where Flyleaf is installed"))?;
    Ok(exe.to_string_lossy().into_owned())
}

/// The settings file as a JSON object; empty when the file does not exist.
/// Fails rather than guessing when the file is not valid, so a broken file is
/// never overwritten.
fn read() -> Result<Map<String, Value>> {
    let path = config_path().ok_or_else(|| anyhow!(t("no settings folder on this computer")))?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e).context(t("could not read Claude's settings file")),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&text) {
        Ok(Value::Object(map)) => Ok(map),
        _ => bail!(t("Claude's settings file is not in the expected format, so it was left untouched")),
    }
}

fn write(map: Map<String, Value>) -> Result<()> {
    let path = config_path().ok_or_else(|| anyhow!(t("no settings folder on this computer")))?;
    let text = serde_json::to_string_pretty(&Value::Object(map))?;
    let tmp = path.with_extension("json.flyleaf-tmp");
    std::fs::write(&tmp, text + "\n").context(t("could not write Claude's settings file"))?;
    std::fs::rename(&tmp, &path).context(t("could not write Claude's settings file"))?;
    Ok(())
}

pub fn status() -> Status {
    if !claude_dir().is_some_and(|dir| dir.is_dir()) {
        return Status::NotInstalled;
    }
    let Ok(map) = read() else { return Status::Disconnected };
    let command = map
        .get("mcpServers")
        .and_then(|servers| servers.get(ENTRY))
        .and_then(|entry| entry.get("command"))
        .and_then(Value::as_str);
    match (command, this_program()) {
        (None, _) => Status::Disconnected,
        (Some(command), Ok(exe)) if command == exe => Status::Connected,
        (Some(_), _) => Status::Stale,
    }
}

/// Add (or refresh) Flyleaf's entry in Claude Desktop's settings.
pub fn connect() -> Result<()> {
    let exe = this_program()?;
    let mut map = read()?;
    let servers = map.entry("mcpServers").or_insert_with(|| json!({}));
    let Value::Object(servers) = servers else {
        bail!(t("Claude's settings file is not in the expected format, so it was left untouched"));
    };
    servers.insert(ENTRY.to_owned(), json!({ "command": exe, "args": ["mcp"] }));
    write(map)
}

/// Remove Flyleaf's entry; everything else in the file is kept.
pub fn disconnect() -> Result<()> {
    let mut map = read()?;
    if let Some(Value::Object(servers)) = map.get_mut("mcpServers") {
        servers.remove(ENTRY);
    }
    write(map)
}

/// The command that connects Claude Code, for people who use it.
pub fn claude_code_command() -> String {
    let exe = this_program().unwrap_or_else(|_| "flyleaf".to_owned());
    format!("claude mcp add {ENTRY} -- \"{exe}\" mcp")
}
