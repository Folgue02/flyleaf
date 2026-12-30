//! Connecting Flyleaf to AI assistant apps, so they can read books.
//!
//! Assistants that support the Model Context Protocol start helper programs
//! listed in their settings file. "Connecting" adds one entry there that runs
//! this same program as `flyleaf mcp`; "disconnecting" removes that entry again.
//! Nothing else is installed and nothing runs unless the assistant starts it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::handover;
use crate::i18n::t;

/// The name of our entry in the assistant's list of connected tools.
const ENTRY: &str = "flyleaf";

/// Held while connections are looked at and changed, which happens aside.
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    /// The app was not found on this computer.
    NotInstalled,
    Disconnected,
    /// Set up, but Claude has not started Flyleaf since: it has to be reopened.
    Waiting,
    Connected,
    /// Connected to another copy of Flyleaf.
    Stale,
}

/// Where Claude Desktop keeps its settings. On Windows there can be two
/// places: the version from the Microsoft Store format has a folder of its
/// own, and does not read the usual one once a file exists there.
fn claude_dirs() -> Vec<PathBuf> {
    // ~/.config/Claude, ~/Library/Application Support/Claude, %APPDATA%\Claude
    let Some(dirs) = directories::BaseDirs::new() else { return Vec::new() };
    let mut found = vec![dirs.config_dir().join("Claude")];
    found.extend(store_packages(&dirs).into_iter().map(|package| package.join("LocalCache/Roaming/Claude")));
    found
}

fn store_packages(dirs: &directories::BaseDirs) -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let Ok(packages) = std::fs::read_dir(dirs.data_local_dir().join("Packages")) else { return Vec::new() };
    let is_claude = |name: &std::ffi::OsStr| name.to_string_lossy().starts_with("Claude_");
    packages.flatten().filter(|entry| is_claude(&entry.file_name())).map(|entry| entry.path()).collect()
}

fn claude_desktop_installed() -> bool {
    let Some(dirs) = directories::BaseDirs::new() else { return false };
    if cfg!(windows) {
        // The older installer keeps every version in a folder "app-1.2.3".
        let own = std::fs::read_dir(dirs.data_local_dir().join("AnthropicClaude"));
        let own = own.is_ok_and(|mut files| {
            files.any(|file| file.is_ok_and(|file| file.file_name().to_string_lossy().starts_with("app-")))
        });
        own || !store_packages(&dirs).is_empty()
    } else if cfg!(target_os = "macos") {
        let places = [PathBuf::from("/Applications"), dirs.home_dir().join("Applications")];
        places.iter().any(|place| place.join("Claude.app").is_dir())
    } else {
        // Packages differ, but all of them leave this folder once opened.
        Path::new("/usr/bin/claude-desktop").exists() || dirs.config_dir().join("Claude").is_dir()
    }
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
fn read(dir: &Path) -> Result<Map<String, Value>> {
    let text = match std::fs::read_to_string(dir.join("claude_desktop_config.json")) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e).context(t("could not read Claude's settings file")),
    };
    // Some Windows editors put this mark in front.
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        _ => bail!(t("Claude's settings file is not in the expected format, so it was left untouched")),
    }
}

fn write(dir: &Path, map: Map<String, Value>) -> Result<()> {
    let text = serde_json::to_string_pretty(&Value::Object(map))?;
    let save = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("claude_desktop_config.json.flyleaf-tmp");
        std::fs::write(&tmp, text + "\n")?;
        std::fs::rename(&tmp, dir.join("claude_desktop_config.json"))
    };
    save().context(t("could not write Claude's settings file"))
}

/// The program that our entry in these settings starts, if there is one.
fn program_in(settings: &Map<String, Value>) -> Option<String> {
    Some(settings.get("mcpServers")?.get(ENTRY)?.get("command")?.as_str()?.to_owned())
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
            App::Desktop => "Claude",
            App::Code => "Claude Code",
        }
    }

    fn installed(self) -> bool {
        match self {
            App::Desktop => claude_desktop_installed(),
            App::Code => claude_code().is_some(),
        }
    }

    /// The programs that our entries start: one for each settings file.
    fn programs(self) -> Vec<Option<String>> {
        match self {
            App::Desktop => {
                claude_dirs().iter().map(|dir| read(dir).ok().and_then(|settings| program_in(&settings))).collect()
            }
            App::Code => vec![program_in(&claude_code_settings())],
        }
    }

    /// What can be told at a glance. See [`Self::tend`] for the rest.
    pub fn status(self) -> Status {
        if !self.installed() {
            return Status::NotInstalled;
        }
        let programs = self.programs();
        if programs.iter().all(Option::is_none) {
            return Status::Disconnected;
        }
        let ours = this_program().ok();
        if ours.is_none() || programs.iter().any(|program| *program != ours) {
            return Status::Stale;
        }
        self.started_since()
    }

    /// Whether what `status` was waiting for has happened. Quick enough to ask
    /// again and again.
    pub fn has_moved_on(self, status: Status) -> bool {
        match status {
            Status::NotInstalled => self.installed(),
            Status::Waiting => self.started_since() == Status::Connected,
            _ => false,
        }
    }

    /// Whether Claude has started Flyleaf since it was connected.
    fn started_since(self) -> Status {
        // New sessions of Claude Code start it by themselves.
        if self == App::Code {
            return Status::Connected;
        }
        let when = |file: PathBuf| std::fs::metadata(file).and_then(|data| data.modified()).ok();
        match (when(self.note("started")), when(self.note("connected"))) {
            (None, _) => Status::Waiting,
            (Some(started), Some(connected)) if started < connected => Status::Waiting,
            _ => Status::Connected,
        }
    }

    /// An empty file whose time says when something last happened.
    fn note(self, what: &str) -> PathBuf {
        let app = if self == App::Desktop { "desktop" } else { "code" };
        crate::settings::books_dir().with_file_name(format!("claude-{app}-{what}"))
    }

    /// Look at the connection and put it right if it can be: when it starts a
    /// copy of Flyleaf that is gone, broken or older than this one. Apps that
    /// were never connected are left alone. Can take a few seconds.
    pub fn tend(self) -> Status {
        let status = self.status();
        if status != Status::Stale {
            return status;
        }
        // Not done by a copy that is being worked on, nor by one that macOS
        // runs from a temporary place until it is moved to Applications.
        let settled = !cfg!(debug_assertions) && this_program().is_ok_and(|exe| !exe.contains("/AppTranslocation/"));
        let ours = this_program().ok();
        let mut programs = self.programs();
        programs.sort();
        programs.dedup();
        // Another copy that is at least as new does just as well. Every
        // settings file has to have one, though.
        let good = programs.iter().all(|program| {
            program.as_ref().is_some_and(|program| Some(program) == ours.as_ref() || !outdated(program))
        });
        if good {
            return self.started_since();
        }
        if settled {
            match self.connect() {
                Ok(()) => return self.status(),
                Err(e) => eprintln!("The connection to {} could not be repaired: {e:#}", self.name()),
            }
        }
        Status::Stale
    }

    /// Add Flyleaf's entry, or replace it so that it starts this copy.
    pub fn connect(self) -> Result<()> {
        let _changing = CHANGING.lock();
        let exe = this_program()?;
        match self {
            App::Desktop => {
                // All of them are read before any is changed.
                let mut files = Vec::new();
                for dir in claude_dirs() {
                    let mut map = read(&dir)?;
                    let servers = map.entry("mcpServers").or_insert_with(|| json!({}));
                    let Value::Object(servers) = servers else {
                        bail!(t("Claude's settings file is not in the expected format, so it was left untouched"));
                    };
                    servers.insert(ENTRY.to_owned(), json!({ "command": exe, "args": ["mcp"] }));
                    files.push((dir, map));
                }
                if files.is_empty() {
                    bail!(t("no settings folder on this computer"));
                }
                for (dir, map) in files {
                    write(&dir, map)?;
                }
            }
            App::Code => {
                let add = |program: &str| {
                    run_claude_code(&["mcp", "add", "--scope", "user", ENTRY, "--", program, "mcp"], None)
                };
                // It refuses to replace an entry that is already there.
                let before = program_in(&claude_code_settings());
                remove_from_claude_code()?;
                add(&exe).inspect_err(|_| {
                    // Better the old connection than none.
                    if let Some(before) = &before {
                        let _ = add(before);
                    }
                })?;
            }
        }
        let _ = std::fs::write(self.note("connected"), "");
        Ok(())
    }

    /// Remove Flyleaf's entry; everything else is kept.
    pub fn disconnect(self) -> Result<()> {
        let _changing = CHANGING.lock();
        if self == App::Code {
            return remove_from_claude_code();
        }
        for dir in claude_dirs() {
            let mut map = read(&dir)?;
            if let Some(Value::Object(servers)) = map.get_mut("mcpServers") {
                if servers.remove(ENTRY).is_some() {
                    write(&dir, map)?;
                }
            }
        }
        Ok(())
    }
}

fn remove_from_claude_code() -> Result<()> {
    let settings = claude_code_settings();
    let listed = |place: &Value| place.get("mcpServers").is_some_and(|s| s.get(ENTRY).is_some());
    // The command that earlier versions gave out to paste only connected the
    // folder it was used in.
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

/// Whether this copy of Flyleaf is older than the one running, or gone, or
/// does not work.
fn outdated(program: &str) -> bool {
    let program = Path::new(program);
    // A drive that cannot be read just now says nothing about it.
    if program.is_absolute() && matches!(program.try_exists(), Ok(false)) {
        return true;
    }
    match handover::version_of(program) {
        Some(version) => numbers(&version) < numbers(env!("CARGO_PKG_VERSION")),
        None => true,
    }
}

/// "0.10.2" as numbers, to compare them.
fn numbers(version: &str) -> Vec<u32> {
    version.split(['.', '-', '+']).map_while(|part| part.parse().ok()).collect()
}

/// Put connections right when the app starts.
pub fn tend_connections() {
    for app in App::ALL {
        app.tend();
    }
}

/// Flyleaf is being uninstalled: leave nothing behind in Claude's settings
/// that starts `program`.
pub fn forget_program(program: Option<String>) {
    let Some(program) = program.or_else(|| this_program().ok()) else { return };
    for app in App::ALL {
        if app.programs().contains(&Some(program.clone())) {
            if let Err(e) = app.disconnect() {
                eprintln!("{} is still connected to Flyleaf: {e:#}", app.name());
            }
        }
    }
}

/// Claude has just started this program as its helper; `client` is the name it
/// gave.
pub fn started_by(client: &str) {
    let client = client.to_ascii_lowercase();
    if client.contains("claude") || client.contains("local-agent") {
        let app = if client.contains("code") { App::Code } else { App::Desktop };
        let _ = std::fs::write(app.note("started"), "");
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
    // On Windows, "claude.exe" in here is Claude Desktop.
    folders.retain(|dir| !dir.ends_with("Microsoft/WindowsApps"));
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
