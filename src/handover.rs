//! Updates for a `flyleaf mcp` that is already running.
//!
//! An assistant keeps its helper running for as long as it is open itself, so
//! after an update it would go on talking to the old Flyleaf. Instead, the
//! running one looks before each message whether its program file was replaced.
//! If so, it starts the new one and from then on only passes messages along.

use std::io::{BufRead as _, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// Set for a program started from here: it leaves updates to the one that
/// started it, so there are never more than two.
const STARTED: &str = "FLYLEAF_MCP_STARTED_BY_FLYLEAF";
/// How long the new program may take to answer for the first time.
const PATIENCE: Duration = Duration::from_secs(10);
/// When to try again with a file that did not work. It may have been only
/// half written.
const RETRY: Duration = Duration::from_secs(30);

/// Tells one version of a file from the next.
type Stamp = (SystemTime, u64);

fn stamp(file: &Path) -> Option<Stamp> {
    let data = std::fs::metadata(file).ok()?;
    Some((data.modified().ok()?, data.len()))
}

pub struct Handover {
    /// Our program file. `None` if updates are not our business.
    program: Option<PathBuf>,
    /// The version of the file that answers now.
    current: Option<Stamp>,
    newer: Option<Newer>,
    failed: Option<(Stamp, Instant)>,
}

impl Handover {
    pub fn new() -> Self {
        let program = std::env::current_exe().ok().filter(|_| std::env::var_os(STARTED).is_none());
        Self::watching(program)
    }

    fn watching(program: Option<PathBuf>) -> Self {
        let current = program.as_deref().and_then(stamp);
        Self { program, current, newer: None, failed: None }
    }

    /// Start the new program if there is one. `hello` is the assistant's
    /// opening message, which the new program has missed. Returns whether
    /// another program answers from now on.
    pub fn check(&mut self, hello: Option<&str>) -> bool {
        let Some(program) = &self.program else { return false };
        // Missing while it is being replaced, or for good: carry on.
        let Some(now) = stamp(program) else { return false };
        if Some(now) == self.current {
            return false;
        }
        if self.failed.is_some_and(|(stamp, when)| stamp == now && when.elapsed() < RETRY) {
            return false;
        }
        match Newer::start(program, hello) {
            Ok((newer, _)) => {
                self.newer = Some(newer);
                self.current = Some(now);
                self.failed = None;
                true
            }
            Err(e) => {
                // Assistants keep this in their logs.
                eprintln!("The updated Flyleaf could not be started: {e:#}");
                self.failed = Some((now, Instant::now()));
                false
            }
        }
    }

    /// Let the new program answer, if there is one. `id` is the message's, if
    /// it wants an answer. `None` means that it is up to this program.
    pub fn forward(&mut self, line: &str, id: Option<&Value>, out: &mut impl Write) -> Option<Result<()>> {
        let result = self.newer.as_mut()?.forward(line, id, out);
        if result.is_err() {
            self.newer = None;
            self.failed = self.current.take().map(|stamp| (stamp, Instant::now()));
        }
        Some(result)
    }
}

/// The version of another copy of Flyleaf. `None` if it does not work.
pub fn version_of(program: &Path) -> Option<String> {
    let hello = json!({
        "jsonrpc": "2.0",
        "id": "flyleaf-hello",
        "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "flyleaf" } },
    });
    let (_, answer) = Newer::start(program, Some(&hello.to_string())).ok()?;
    let answer: Value = serde_json::from_str(&answer).ok()?;
    Some(answer.pointer("/result/serverInfo/version")?.as_str()?.to_owned())
}

struct Newer {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
}

impl Newer {
    /// Also returns its answer to `hello`.
    fn start(program: &Path, hello: Option<&str>) -> Result<(Newer, String)> {
        let mut command = Command::new(program);
        command.arg("mcp").env(STARTED, "1").stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        {
            // Without a console window flashing up.
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            bail!("no connection to it");
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut newer = Newer { child, input, output: rx };

        // Only trust it with messages once it has answered one.
        let ping = json!({ "jsonrpc": "2.0", "id": "flyleaf-hello", "method": "ping" }).to_string();
        let first = hello.unwrap_or(&ping);
        let id = serde_json::from_str::<Value>(first)?.get("id").cloned().unwrap_or(Value::Null);
        newer.send(first)?;
        let until = Instant::now() + PATIENCE;
        let answer = loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = newer.output.recv_timeout(left).map_err(|_| anyhow!("it did not answer"))?;
            if answers(&line, &id) {
                break line;
            }
        };
        if hello.is_some() {
            newer.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string())?;
        }
        Ok((newer, answer))
    }

    fn send(&mut self, line: &str) -> std::io::Result<()> {
        writeln!(self.input, "{line}")?;
        self.input.flush()
    }

    fn forward(&mut self, line: &str, id: Option<&Value>, out: &mut impl Write) -> Result<()> {
        self.send(line)?;
        let Some(id) = id else { return Ok(()) };
        loop {
            let line = self.output.recv().map_err(|_| anyhow!("it stopped"))?;
            writeln!(out, "{line}")?;
            out.flush()?;
            if answers(&line, id) {
                return Ok(());
            }
        }
    }
}

impl Drop for Newer {
    fn drop(&mut self) {
        // It is between two messages, so there is nothing to lose.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether this line is the answer to the message with this id.
fn answers(line: &str, id: &Value) -> bool {
    serde_json::from_str::<Value>(line)
        .is_ok_and(|msg| msg.get("id") == Some(id) && msg.get("method").is_none())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// Put a stand-in for the program in place, the way an installer does.
    fn install(file: &Path, script: &str) {
        let new = file.with_extension("new");
        std::fs::write(&new, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&new, file).unwrap();
    }

    /// Answers every message with its own name.
    fn named(name: &str) -> String {
        format!(r#"while read -r line; do echo '{{"id":1,"result":"{name}"}}'; done"#)
    }

    #[test]
    fn follows_updates() {
        let dir = std::env::temp_dir().join(format!("flyleaf-handover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flyleaf");
        let hello = r#"{"id":1,"method":"initialize"}"#;
        let ask = r#"{"id":1,"method":"tools/list"}"#;
        let answer = |handover: &mut Handover| {
            let mut out = Vec::new();
            let done = handover.forward(ask, Some(&json!(1)), &mut out);
            done.map(|result| result.map(|()| String::from_utf8(out).unwrap()))
        };

        install(&file, "exit 0");
        let mut handover = Handover::watching(Some(file.clone()));
        assert!(!handover.check(Some(hello)));
        assert!(answer(&mut handover).is_none());

        install(&file, &named("second"));
        assert!(handover.check(Some(hello)));
        assert!(!handover.check(Some(hello)));
        assert!(answer(&mut handover).unwrap().unwrap().contains("second"));

        // A broken one is not used; the one before goes on.
        install(&file, "exit 1");
        assert!(!handover.check(Some(hello)));
        assert!(answer(&mut handover).unwrap().unwrap().contains("second"));

        install(&file, &named("the fourth"));
        assert!(handover.check(Some(hello)));
        assert!(answer(&mut handover).unwrap().unwrap().contains("the fourth"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
