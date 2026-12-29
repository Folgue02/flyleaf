//! Connecting Flyleaf to AI assistant apps, so they can read books.
//!
//! Assistants that support the Model Context Protocol start helper programs
//! listed in their settings file. "Connecting" adds one entry there that runs
//! this same program as `flyleaf mcp`; "disconnecting" removes that entry again.
//! Nothing else is installed and nothing runs unless the assistant starts it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::i18n::t;

/// The name of our entry in the assistant's list of connected tools.
const ENTRY: &str = "flyleaf";

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    /// The app was not found on this computer.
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
    let exe = exe.to_string_lossy().into_owned();
    // What Linux adds once an update has replaced the file of a program that
    // is still open.
    Ok(exe.strip_suffix(" (deleted)").map(str::to_owned).unwrap_or(exe))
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

/// The Claude apps Flyleaf can be connected to.
#[derive(Clone, Copy, PartialEq)]
pub enum App {
    Desktop,
    /// Claude in a terminal. It looks after its own settings, so changes go
    /// through its own command.
    Code,
}

impl App {
    pub const ALL: [App; 2] = [App::Desktop, App::Code];

    pub fn name(self) -> &'static str {
        match self {
            App::Desktop => "Claude Desktop",
            App::Code => "Claude Code",
        }
    }

    /// The program that our entry starts, if there is one.
    fn connected_program(self) -> Option<String> {
        let map = match self {
            App::Desktop => read().unwrap_or_default(),
            App::Code => claude_code_settings(),
        };
        let entry = map.get("mcpServers")?.get(ENTRY)?;
        Some(entry.get("command")?.as_str()?.to_owned())
    }

    pub fn status(self) -> Status {
        let installed = match self {
            App::Desktop => claude_dir().is_some_and(|dir| dir.is_dir()),
            App::Code => claude_code().is_some(),
        };
        if !installed {
            return Status::NotInstalled;
        }
        match (self.connected_program(), this_program()) {
            (None, _) => Status::Disconnected,
            (Some(command), Ok(exe)) if command == exe => Status::Connected,
            (Some(_), _) => Status::Stale,
        }
    }

    /// Add Flyleaf's entry, or point it at this copy of Flyleaf.
    pub fn connect(self) -> Result<()> {
        let exe = this_program()?;
        match self {
            App::Desktop => {
                let mut map = read()?;
                let servers = map.entry("mcpServers").or_insert_with(|| json!({}));
                let Value::Object(servers) = servers else {
                    bail!(t("Claude's settings file is not in the expected format, so it was left untouched"));
                };
                servers.insert(ENTRY.to_owned(), json!({ "command": exe, "args": ["mcp"] }));
                write(map)
            }
            App::Code => {
                let add = |program: &str| {
                    run_claude_code(&["mcp", "add", "--scope", "user", ENTRY, "--", program, "mcp"], None)
                };
                // It refuses to replace an entry that is already there.
                let before = self.connected_program();
                self.disconnect()?;
                add(&exe).inspect_err(|_| {
                    // Better the old connection than none.
                    if let Some(before) = &before {
                        let _ = add(before);
                    }
                })
            }
        }
    }

    /// Remove Flyleaf's entry; everything else is kept.
    pub fn disconnect(self) -> Result<()> {
        match self {
            App::Desktop => {
                let mut map = read()?;
                if let Some(Value::Object(servers)) = map.get_mut("mcpServers") {
                    servers.remove(ENTRY);
                }
                write(map)
            }
            App::Code => {
                let settings = claude_code_settings();
                let listed = |place: &Value| place.get("mcpServers").is_some_and(|s| s.get(ENTRY).is_some());
                // The command that earlier versions gave out to paste only
                // connected the folder it was used in.
                if let Some(Value::Object(projects)) = settings.get("projects") {
                    for (folder, _) in projects.iter().filter(|(_, project)| listed(project)) {
                        let folder = Path::new(folder);
                        if folder.is_dir() {
                            run_claude_code(&["mcp", "remove", "--scope", "local", ENTRY], Some(folder))?;
                        }
                    }
                }
                if settings.get("mcpServers").is_some_and(|s| s.get(ENTRY).is_some()) {
                    run_claude_code(&["mcp", "remove", "--scope", "user", ENTRY], None)?;
                }
                Ok(())
            }
        }
    }
}

/// Point connections at this program if Flyleaf was moved: that is, if the one
/// they start no longer exists. Another copy that still does is left alone,
/// and so are apps that were never connected.
pub fn repair_connections() {
    let Ok(exe) = this_program() else { return };
    // Neither a copy being worked on, nor one that macOS runs from a temporary
    // place until it is moved to Applications.
    if cfg!(debug_assertions) || exe.contains("/AppTranslocation/") {
        return;
    }
    for app in App::ALL {
        let gone = app.connected_program().is_some_and(|program| {
            let program = Path::new(&program);
            program.is_absolute() && matches!(program.try_exists(), Ok(false))
        });
        if gone && app.status() == Status::Stale {
            // If it fails, the connection window still offers to do it.
            if let Err(e) = app.connect() {
                eprintln!("The connection to {} could not be repaired: {e:#}", app.name());
            }
        }
    }
}

/// Where Claude Code is. Apps started from a menu often do not get the search
/// path of a terminal, so the usual places are tried as well.
fn claude_code() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    if let Some(dirs) = directories::BaseDirs::new() {
        let home = dirs.home_dir();
        folders.extend([home.join(".local/bin"), home.join(".claude/local"), home.join(".npm-global/bin")]);
        if cfg!(windows) {
            folders.push(dirs.config_dir().join("npm"));
        }
    }
    folders.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    folders.iter().flat_map(|dir| names.iter().map(move |name| dir.join(name))).find(|file| file.is_file())
}

/// Claude Code's own settings, only ever read here.
fn claude_code_settings() -> Map<String, Value> {
    let folder = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned()));
    folder
        .and_then(|dir| std::fs::read(dir.join(".claude.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn run_claude_code(args: &[&str], folder: Option<&Path>) -> Result<()> {
    let program = claude_code().ok_or_else(|| anyhow!(t("Claude Code was not found on this computer")))?;
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        // Without a console window flashing up.
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().context(t("Claude Code could not be started"))?;
    if !output.status.success() {
        let said = if output.stderr.is_empty() { &output.stdout } else { &output.stderr };
        let said: String = String::from_utf8_lossy(said).trim().chars().take(300).collect();
        bail!("{said}");
    }
    Ok(())
}
