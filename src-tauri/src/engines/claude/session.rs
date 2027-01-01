use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::timeout;

#[cfg(test)]
use super::protocol::user_message;
use super::protocol::{
    Event, PermissionDecision, StdinMessage, decode_event, encode_line, initialize_request,
    interrupt_request, mcp_response, permission_response, set_effort_request, set_model_request,
    stop_task_request, user_prompt_message,
};
use crate::engines::EngineOutput;
pub(crate) use crate::engines::ask_host;
use crate::engines::child::{ChildSpec, HANDSHAKE_TIMEOUT, JsonChild};
use crate::engines::prompt::Prompt;
use crate::error::{Error, Result};

/// One long-lived `claude -p` process speaking NDJSON on stdin/stdout.
pub struct ClaudeSession {
    child: JsonChild,
    next_request_id: u64,
}

impl ClaudeSession {
    /// Starts the CLI and waits for it to take the initialize handshake. `sdk_servers` are the
    /// MCP servers the host answers itself, named in the handshake; MCP messages the CLI sends
    /// meanwhile go to the host through `host`.
    pub async fn spawn(
        mut spec: ChildSpec,
        sdk_servers: Vec<String>,
        host: &mpsc::UnboundedSender<EngineOutput>,
    ) -> Result<Self> {
        spec.set.push(("CLAUDE_CODE_ENTRYPOINT", "sdk-ts"));
        let mut session = Self {
            child: JsonChild::spawn(spec)?,
            next_request_id: 1,
        };

        timeout(
            HANDSHAKE_TIMEOUT,
            session.handshake_initialize(sdk_servers, host),
        )
        .await
        .map_err(|_| Error::Engine("timed out waiting for Claude to start".into()))??;
        Ok(session)
    }

    async fn handshake_initialize(
        &mut self,
        sdk_servers: Vec<String>,
        host: &mpsc::UnboundedSender<EngineOutput>,
    ) -> Result<()> {
        let request_id = self.alloc_request_id("init");
        self.write_message(&initialize_request(&request_id, sdk_servers))
            .await?;
        loop {
            match self.next_event().await? {
                Some(Event::ControlResponse {
                    request_id: response_id,
                    ok,
                }) if response_id == request_id => {
                    if !ok {
                        return Err(Error::Engine("initialize handshake failed".into()));
                    }
                    return Ok(());
                }
                // The CLI connects its MCP servers before it answers the handshake.
                Some(Event::McpMessage {
                    request_id,
                    message,
                    server_name,
                }) => {
                    let reply = ask_host(host, server_name, message).await;
                    self.answer_mcp(&request_id, reply).await?;
                }
                Some(_) => continue,
                None => {
                    return Err(Error::Engine(
                        "claude exited during initialize handshake".into(),
                    ));
                }
            }
        }
    }

    #[cfg(test)]
    pub async fn send_user(&mut self, text: impl Into<String>) -> Result<()> {
        self.write_message(&user_message(text.into())).await
    }

    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<()> {
        self.write_message(&user_prompt_message(prompt)).await
    }

    pub async fn answer_tool(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<()> {
        self.write_message(&permission_response(request_id, decision))
            .await
    }

    pub async fn answer_mcp(&mut self, request_id: &str, response: Value) -> Result<()> {
        self.write_message(&mcp_response(request_id, response))
            .await
    }

    pub async fn interrupt(&mut self) -> Result<()> {
        let request_id = self.alloc_request_id("int");
        self.write_message(&interrupt_request(&request_id)).await
    }

    pub async fn stop_task(&mut self, task_id: String) -> Result<()> {
        let request_id = self.alloc_request_id("stop");
        self.write_message(&stop_task_request(&request_id, task_id))
            .await
    }

    pub async fn set_model(&mut self, model: Option<String>) -> Result<()> {
        let request_id = self.alloc_request_id("model");
        self.write_message(&set_model_request(&request_id, model))
            .await
    }

    pub async fn set_effort(&mut self, effort: Option<String>) -> Result<()> {
        let request_id = self.alloc_request_id("effort");
        self.write_message(&set_effort_request(&request_id, effort))
            .await
    }

    /// Cancel safe, so the pump can race this against commands in `select!` without dropping
    /// half a line. `None` once stdout closes.
    pub async fn next_event(&mut self) -> Result<Option<Event>> {
        self.child
            .read_with(|line| decode_line(&String::from_utf8_lossy(line)))
            .await
    }

    #[cfg(test)]
    pub async fn wait_for_turn_or_tool(&mut self) -> Result<Event> {
        loop {
            match self.next_event().await? {
                Some(event @ (Event::CanUseTool(_) | Event::Result { .. })) => return Ok(event),
                Some(_) => continue,
                None => return Err(Error::Engine("claude exited before result".into())),
            }
        }
    }

    /// The CLI's pid, which is also its process group id.
    pub fn pid(&self) -> Option<u32> {
        self.child.pid()
    }

    /// The longest `shutdown` takes.
    pub const STOPS_WITHIN: Duration = crate::engines::child::STOPS_WITHIN;

    /// Stops the CLI and everything it started.
    pub async fn shutdown(&mut self) {
        self.child.shutdown().await;
    }

    async fn write_message(&mut self, message: &StdinMessage) -> Result<()> {
        self.child.write_line(&encode_line(message)?).await
    }

    fn alloc_request_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}", self.next_request_id);
        self.next_request_id += 1;
        id
    }
}

/// One line of the CLI's stdout as an event. Blank lines are skipped, and so is anything that
/// isn't an event (a stray print, a truncated payload): one bad line must not take the session
/// down with it, since the CLI keeps running and the next line is usually fine.
fn decode_line(line: &str) -> Option<Event> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    match decode_event(trimmed) {
        Ok(event) => Some(event),
        Err(error) => {
            let shown: String = trimmed.chars().take(200).collect();
            log::warn!("claude: skipping a line that isn't an event ({error}): {shown}");
            None
        }
    }
}

#[cfg(test)]
pub fn allow_input(input: Value) -> PermissionDecision {
    PermissionDecision::Allow {
        updated_input: input,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::time::timeout;

    #[test]
    fn a_line_that_is_not_an_event_is_skipped_not_fatal() {
        assert!(decode_line("").is_none());
        assert!(decode_line("   \n").is_none());
        assert!(decode_line("Warning: something the CLI printed").is_none());
        assert!(decode_line(r#"{"type":"system","subtype":"init"}"#).is_none());
        assert!(matches!(
            decode_line(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
            Some(Event::Init { .. })
        ));
    }

    /// A CLI that takes the handshake, prints a line that isn't an event, then ends a turn.
    const NOISY_CLI: &str = r#"
import json, sys
init = json.loads(sys.stdin.readline())
print(json.dumps({"type": "control_response", "response": {"subtype": "success", "request_id": init["request_id"]}}), flush=True)
print("not json at all", flush=True)
print(json.dumps({"type": "result", "subtype": "success", "is_error": False}), flush=True)
sys.stdin.readline()
"#;

    #[tokio::test]
    async fn a_bad_line_mid_stream_does_not_end_the_session() {
        let spec = python("noisy", vec!["-c".into(), NOISY_CLI.into()]);
        let mut session = spawn(spec).await.unwrap();

        assert!(matches!(
            session.next_event().await.unwrap(),
            Some(Event::Result {
                is_error: false,
                ..
            })
        ));
        session.shutdown().await;
    }

    /// Starts a command in a session of its own, as the real CLI runs every shell command, and
    /// writes its pid to the file named in its first argument.
    const DETACHING_CLI: &str = r#"
import json, subprocess, sys
init = json.loads(sys.stdin.readline())
print(json.dumps({"type": "control_response", "response": {"subtype": "success", "request_id": init["request_id"]}}), flush=True)
server = subprocess.Popen(["sleep", "60"], start_new_session=True)
open(sys.argv[1], "w").write(str(server.pid))
print(json.dumps({"type": "result", "subtype": "success", "is_error": False}), flush=True)
sys.stdin.readline()
"#;

    /// Bug: deleting a thread left the dev server its agent started running.
    #[tokio::test]
    async fn shutdown_stops_a_command_started_in_its_own_session() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let spec = python(
            "detaching",
            vec![
                "-c".into(),
                DETACHING_CLI.into(),
                pid_file.to_string_lossy().into_owned(),
            ],
        );
        let mut session = spawn(spec).await.unwrap();
        assert!(matches!(
            session.next_event().await.unwrap(),
            Some(Event::Result { .. })
        ));
        let server: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();

        session.shutdown().await;

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        // Once killed, it's a zombie until init reaps it; `ps` tells the two apart.
        let running = || {
            let out = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", &server.to_string()])
                .output()
                .unwrap();
            let stat = String::from_utf8_lossy(&out.stdout);
            !stat.trim().is_empty() && !stat.trim().starts_with('Z')
        };
        while running() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!running(), "the detached command outlived the session");
    }

    /// A CLI started where the tests run, in their environment.
    fn cli(label: &str, binary: &str, args: Vec<String>) -> ChildSpec {
        ChildSpec {
            name: "claude",
            label: label.into(),
            binary: PathBuf::from(binary),
            args,
            cwd: std::env::current_dir().unwrap(),
            env: None,
            set: Vec::new(),
        }
    }

    fn python(label: &str, args: Vec<String>) -> ChildSpec {
        cli(label, "python3", args)
    }

    fn mock_python() -> ChildSpec {
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/engines/claude/mock_claude.py");
        python("mock", vec![script.to_string_lossy().into_owned()])
    }

    async fn spawn(spec: ChildSpec) -> Result<ClaudeSession> {
        ClaudeSession::spawn(spec, Vec::new(), &host()).await
    }

    fn host() -> mpsc::UnboundedSender<EngineOutput> {
        mpsc::unbounded_channel().0
    }

    #[tokio::test]
    async fn spawn_mock_cli_covers_control_protocol() {
        let mut session = spawn(mock_python()).await.unwrap();

        assert_eq!(
            session.next_event().await.unwrap(),
            Some(Event::Init {
                session_id: "sess-1".into(),
            })
        );

        session.send_user("first: run echo").await.unwrap();
        let Event::CanUseTool(req) = session.wait_for_turn_or_tool().await.unwrap() else {
            panic!("expected can_use_tool");
        };
        session
            .answer_tool(&req.request_id, allow_input(req.input.clone()))
            .await
            .unwrap();
        assert!(matches!(
            session.wait_for_turn_or_tool().await.unwrap(),
            Event::Result {
                is_error: false,
                ..
            }
        ));

        session.send_user("second: count slowly").await.unwrap();
        assert!(matches!(
            session.next_event().await.unwrap(),
            Some(Event::Assistant { .. })
        ));
        session.interrupt().await.unwrap();
        let mut saw_ack = false;
        loop {
            match session.next_event().await.unwrap() {
                Some(Event::ControlResponse { request_id, ok }) => {
                    assert!(request_id.starts_with("int-"), "{request_id}");
                    assert!(ok);
                    saw_ack = true;
                }
                Some(Event::Result { is_error, .. }) => {
                    assert!(is_error);
                    break;
                }
                Some(_) => {}
                None => panic!("mock exited early"),
            }
        }
        assert!(saw_ack);
        session.shutdown().await;
    }

    #[tokio::test]
    #[ignore = "talks to a real `claude` binary; cargo test -- --ignored --nocapture"]
    async fn live_claude_control_protocol() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_path_buf();

        let live = |resume: Option<String>, extra: &[&str]| {
            let mut args = super::super::argv(&crate::engines::LaunchConfig {
                cwd: cwd.clone(),
                resume,
                ..Default::default()
            });
            args.extend(extra.iter().map(|arg| arg.to_string()));
            ChildSpec {
                cwd: cwd.clone(),
                ..cli("live", "claude", args)
            }
        };
        let mut session = spawn(live(
            None,
            &["--max-turns", "4", "--permission-mode", "plan"],
        ))
        .await
        .expect("spawn claude");

        session
            .send_user(
                "Write a file named spike-ok.txt in the current directory containing the word ok.",
            )
            .await
            .unwrap();

        let first = timeout(Duration::from_secs(60), session.wait_for_turn_or_tool())
            .await
            .expect("timed out waiting for can_use_tool")
            .unwrap();
        let Event::CanUseTool(req) = first else {
            panic!("expected can_use_tool, got {first:?}");
        };
        eprintln!("can_use_tool {}", req.tool_name);
        session
            .answer_tool(&req.request_id, allow_input(req.input.clone()))
            .await
            .unwrap();

        session
            .send_user("Count slowly from 1 to 1000 in words, one number per sentence.")
            .await
            .unwrap();
        let _ = timeout(Duration::from_secs(20), session.next_event()).await;
        session.interrupt().await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        let mut session_id = None;
        loop {
            if tokio::time::Instant::now() > deadline {
                break;
            }
            match timeout(Duration::from_secs(5), session.next_event()).await {
                Ok(Ok(Some(Event::Result { session_id: id, .. }))) => {
                    session_id = id;
                    break;
                }
                Ok(Ok(None)) => break,
                Ok(Ok(Some(Event::CanUseTool(req)))) => {
                    let _ = session
                        .answer_tool(
                            &req.request_id,
                            PermissionDecision::Deny {
                                message: "interrupt spike".into(),
                            },
                        )
                        .await;
                }
                Ok(Ok(Some(Event::ControlResponse { request_id, ok }))) => {
                    eprintln!("interrupt ack {request_id} ok={ok}");
                }
                _ => continue,
            }
        }

        let session_id = session_id.unwrap_or_else(|| "unknown".into());
        session.shutdown().await;

        let mut resumed = spawn(live(Some(session_id.clone()), &["--max-turns", "1"]))
            .await
            .unwrap();
        eprintln!("resumed {session_id}");
        resumed
            .send_user("Reply with exactly the word resumed. Do not use tools.")
            .await
            .unwrap();
        let resumed_turn = timeout(Duration::from_secs(45), async {
            loop {
                match resumed.wait_for_turn_or_tool().await.unwrap() {
                    Event::CanUseTool(req) => {
                        resumed
                            .answer_tool(
                                &req.request_id,
                                PermissionDecision::Deny {
                                    message: "not needed".into(),
                                },
                            )
                            .await
                            .unwrap();
                    }
                    Event::Result { .. } => break,
                    other => panic!("unexpected {other:?}"),
                }
            }
        })
        .await;
        assert!(resumed_turn.is_ok(), "resume turn timed out");
        resumed.shutdown().await;
    }
}
