//! An engine CLI as a child process: started in its own process group, in the login shell's
//! environment, and stopped along with everything it started.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::error::{Error, Result};
use crate::process_tree::Family;

/// How long a CLI gets to exit after SIGTERM before its process group is killed.
pub const SIGTERM_GRACE: Duration = Duration::from_secs(5);

/// The longest [`stop_tree`] takes: the CLI's grace after SIGTERM, then a moment to kill it.
pub const STOPS_WITHIN: Duration = Duration::from_secs(SIGTERM_GRACE.as_secs() + 1);

const LINE_BUFFER_KEEP: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ChildSpec {
    /// The engine as its log lines name it.
    pub name: &'static str,
    /// Names the session in its log lines.
    pub label: String,
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Replaces the app's environment when given.
    pub env: Option<HashMap<String, String>>,
}

/// A CLI that speaks one JSON message per line on stdin and stdout.
pub struct JsonChild {
    name: &'static str,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    /// The line being read. It lives here, not in `read`, so a read cancelled by `select!`
    /// keeps what it had and the next call finishes the same line.
    pending: Vec<u8>,
}

impl JsonChild {
    pub fn spawn(spec: ChildSpec) -> Result<Self> {
        let name = spec.name;
        let mut command = Command::new(&spec.binary);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        {
            command.process_group(0);
        }
        if let Some(vars) = &spec.env {
            command.env_clear();
            command.envs(vars);
        }
        let mut child = command.spawn().map_err(|error| {
            // The folder it starts in being gone fails the same way as the CLI missing.
            if spec.cwd.is_dir() {
                Error::Engine(format!(
                    "failed to spawn {}: {error}",
                    spec.binary.display()
                ))
            } else {
                Error::Engine(format!(
                    "failed to start {}: its folder {} doesn't exist",
                    spec.binary.display(),
                    spec.cwd.display()
                ))
            }
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Engine(format!("{name} stdin missing")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Engine(format!("{name} stdout missing")))?;
        if let Some(stderr) = child.stderr.take() {
            let label = spec.label;
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr);
                // Bytes, not `read_line`: one non-UTF-8 byte would stop the drain, and a CLI
                // writing to a full, unread stderr pipe blocks.
                let mut line = Vec::new();
                loop {
                    line.clear();
                    match reader.read_until(b'\n', &mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => log::warn!(
                            "{name} stderr ({label}): {}",
                            String::from_utf8_lossy(&line).trim_end()
                        ),
                    }
                }
            });
        }
        Ok(Self {
            name,
            child,
            stdin,
            stdout: BufReader::new(stdout),
            pending: Vec::new(),
        })
    }

    /// The next JSON message, or `None` once stdout closes. Cancel safe. A line that isn't JSON
    /// (a stray print) is skipped: the CLI keeps running and the next line is usually fine.
    pub async fn read(&mut self) -> Result<Option<Value>> {
        loop {
            let read = self
                .stdout
                .read_until(b'\n', &mut self.pending)
                .await
                .map_err(|error| Error::Engine(error.to_string()))?;
            if read == 0 && self.pending.is_empty() {
                return Ok(None);
            }
            let parsed = serde_json::from_slice::<Value>(&self.pending);
            let blank = self.pending.iter().all(u8::is_ascii_whitespace);
            if let (Err(error), false) = (&parsed, blank) {
                let shown: String = String::from_utf8_lossy(&self.pending)
                    .chars()
                    .take(200)
                    .collect();
                log::warn!(
                    "{}: skipping a line that isn't JSON ({error}): {}",
                    self.name,
                    shown.trim_end()
                );
            }
            // Kept between lines, but one huge payload doesn't stay allocated.
            self.pending.clear();
            self.pending.shrink_to(LINE_BUFFER_KEEP);
            if let Ok(message) = parsed {
                return Ok(Some(message));
            }
            if read == 0 {
                return Ok(None);
            }
        }
    }

    pub async fn write(&mut self, message: &Value) -> Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|error| Error::Engine(error.to_string()))?;
        self.stdin
            .flush()
            .await
            .map_err(|error| Error::Engine(error.to_string()))
    }

    /// The CLI's pid, which is also its process group id.
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// Stops the CLI and everything it started, within [`STOPS_WITHIN`].
    pub async fn shutdown(&mut self) {
        let _ = self.stdin.shutdown().await;
        stop_tree(&mut self.child).await;
    }
}

/// Stops a CLI and everything it started. Its own group (`process_group(0)`) isn't enough: a
/// CLI can run each shell command in a session of its own, so the servers and test runs an agent
/// started are found as the CLI's descendants and stopped with it.
pub async fn stop_tree(child: &mut Child) {
    let pgid = child.id().map(|pid| pid as i32);
    let roots: Vec<u32> = child.id().into_iter().collect();
    let mut family = tokio::task::spawn_blocking(move || Family::of(&roots))
        .await
        .unwrap_or_default();
    if let Some(pgid) = pgid {
        // SAFETY: killpg takes plain integers and has no memory-safety preconditions.
        let _ = unsafe { libc::killpg(pgid, libc::SIGTERM) };
    }
    family = signal_family(family, libc::SIGTERM).await;
    let _ = timeout(SIGTERM_GRACE, child.wait()).await;
    // The CLI exiting on SIGTERM doesn't mean its children did; `kill_on_drop` only reaches
    // the CLI itself.
    if let Some(pgid) = pgid {
        // SAFETY: as above.
        let _ = unsafe { libc::killpg(pgid, libc::SIGKILL) };
    }
    signal_family(family, libc::SIGKILL).await;
    let _ = child.kill().await;
}

/// Walking the process table blocks, so it's kept off the runtime.
async fn signal_family(mut family: Family, signal: i32) -> Family {
    if family.is_empty() {
        return family;
    }
    tokio::task::spawn_blocking(move || {
        family.signal(signal);
        family
    })
    .await
    .unwrap_or_default()
}
