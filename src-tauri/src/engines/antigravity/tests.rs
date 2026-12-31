use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::engines::{HostToolCall, ToolCallStatus, ToolRole};

/// Antigravity engines whose `agy` on PATH is the mock ACP server.
fn mock_agy() -> (AntigravityEngines, tempfile::TempDir) {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/engines/antigravity/mock_agy.py");
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("agy");
    std::fs::write(
        &shim,
        format!("#!/bin/sh\nexec python3 '{}' \"$@\"\n", script.display()),
    )
    .unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let env = ShellEnv::from_vars([("PATH".to_string(), path)]);
    (AntigravityEngines::new(Arc::new(RwLock::new(env))), dir)
}

/// A running session, and what it has reported. The host's tools are answered as it reads.
struct Live {
    commands: mpsc::UnboundedSender<EngineCommand>,
    output: mpsc::UnboundedReceiver<EngineOutput>,
    _dir: tempfile::TempDir,
}

async fn launch(config: LaunchConfig) -> Result<Live> {
    let (engines, dir) = mock_agy();
    let (sender, output) = mpsc::unbounded_channel();
    let config = LaunchConfig {
        cwd: dir.path().to_path_buf(),
        instructions: "Product brief.".into(),
        host_tools: Some(HostToolsConfig {
            server_name: "cormux".into(),
            allowed: vec!["get_thread".into()],
            disallowed: Vec::new(),
            instructions: "Tools brief.".into(),
        }),
        ..config
    };
    let handle = engines.launch(config, sender).await?;
    Ok(Live {
        commands: handle.commands,
        output,
        _dir: dir,
    })
}

fn serve(call: HostToolCall) {
    let params = &call.message["params"];
    let text = format!("{} for {}", params["name"], params["arguments"]["id"]);
    let reply = json!({
        "jsonrpc": "2.0", "id": call.message["id"],
        "result": { "content": [{ "type": "text", "text": text }] },
    });
    let _ = call.respond.send(reply);
}

impl Live {
    fn prompt(&self, text: &str) {
        self.commands
            .send(EngineCommand::Prompt(text.into()))
            .unwrap();
    }

    async fn next(&mut self) -> EngineOutput {
        loop {
            let reported = timeout(Duration::from_secs(10), self.output.recv())
                .await
                .expect("the engine reports within 10s")
                .expect("the engine is still running");
            match reported {
                EngineOutput::HostTool(call) => serve(call),
                other => return other,
            }
        }
    }

    /// What the agent said up to the turn's end, and that end.
    async fn turn(&mut self) -> (String, StopReason, Option<String>) {
        let mut said = String::new();
        loop {
            match self.next().await {
                EngineOutput::Event(AgentEvent::MessageChunk {
                    role: MessageRole::Agent,
                    text,
                }) => said.push_str(&text),
                EngineOutput::TurnEnded {
                    stop_reason,
                    error,
                    next_queued,
                } => {
                    assert!(!next_queued);
                    return (said.trim().to_string(), stop_reason, error);
                }
                _ => {}
            }
        }
    }

    async fn permission(&mut self) -> PermissionRequest {
        loop {
            if let EngineOutput::Permission(request) = self.next().await {
                return request;
            }
        }
    }
}

#[tokio::test]
async fn a_turn_names_its_session_streams_its_reply_and_reports_usage() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("hello there");

    let EngineOutput::Event(AgentEvent::SessionStarted { session_id }) = live.next().await else {
        panic!("the session is named first");
    };
    assert_eq!(session_id, "sess-1");
    let (mut thought, mut said, mut usage) = (String::new(), String::new(), None);
    loop {
        match live.next().await {
            EngineOutput::Event(AgentEvent::MessageChunk { role, text }) => match role {
                MessageRole::Thought => thought.push_str(&text),
                MessageRole::Agent => said.push_str(&text),
            },
            EngineOutput::Usage {
                used_tokens,
                context_size,
                turn_cost_usd,
                ..
            } => usage = Some((used_tokens, context_size, turn_cost_usd)),
            EngineOutput::TurnEnded { stop_reason, .. } => {
                assert_eq!(stop_reason, StopReason::EndTurn);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(thought, "thinking");
    // The reply follows the thought as a message of its own.
    assert_eq!(said, "\n\necho: hello there ");
    assert_eq!(usage, Some((11734, 1048576, None)));
}

#[tokio::test]
async fn the_session_is_told_the_brief_and_given_the_hosts_tools() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("brief");
    assert_eq!(
        live.turn().await.0,
        "brief=Product brief.\n\nTools brief. servers=cormux"
    );
}

#[tokio::test]
async fn a_command_waits_for_approval_and_runs_or_not_as_answered() {
    for (answer, said, status, printed) in [
        (
            PermissionAnswer::Allow,
            "ran it",
            ToolCallStatus::Completed,
            Some("a.txt"),
        ),
        (
            PermissionAnswer::Deny {
                message: "no".into(),
            },
            "denied",
            ToolCallStatus::Failed,
            None,
        ),
    ] {
        let mut live = launch(LaunchConfig::default()).await.unwrap();
        live.prompt("run it");
        let request = live.permission().await;
        assert_eq!(request.tool, "Shell");
        assert_eq!(request.tool_call_id.as_deref(), Some("call-1"));
        assert_eq!(request.detail.as_deref(), Some("ls -la"));
        request.respond.send(answer).unwrap();

        let (mut ended, mut kept, mut reply) = (None, None, String::new());
        loop {
            match live.next().await {
                EngineOutput::Event(AgentEvent::ToolCallUpdate { status, output, .. }) => {
                    ended = status;
                    kept = output;
                }
                EngineOutput::Event(AgentEvent::MessageChunk { text, .. }) => reply.push_str(&text),
                EngineOutput::TurnEnded { .. } => break,
                _ => {}
            }
        }
        assert_eq!(ended, Some(status));
        assert_eq!(kept.as_deref(), printed);
        assert_eq!(reply.trim(), said);
    }
}

#[tokio::test]
async fn the_hosts_tools_are_reached_over_http_and_run_unasked_only_when_allowed() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("tool get_thread");
    assert_eq!(live.turn().await.0, r#"tool said: "get_thread" for "t9""#);

    live.prompt("tool create_thread");
    let request = live.permission().await;
    assert_eq!(
        request.role,
        ToolRole::Mcp {
            server: "Cormux".into(),
            action: "Create thread".into(),
        }
    );
    request.respond.send(PermissionAnswer::Allow).unwrap();
    assert_eq!(
        live.turn().await.0,
        r#"tool said: "create_thread" for "t9""#
    );

    live.prompt("tool create_thread");
    let refusal = PermissionAnswer::Deny {
        message: "Not now".into(),
    };
    live.permission().await.respond.send(refusal).unwrap();
    assert_eq!(live.turn().await.0, "tool said: denied");
}

#[tokio::test]
async fn a_prompt_sent_mid_turn_joins_it_and_the_turn_ends_once() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("slow start");
    live.prompt("and this");
    let (said, reason, _) = live.turn().await;
    assert_eq!(said, "joined: and this");
    assert_eq!(reason, StopReason::EndTurn);

    live.prompt("hello");
    assert_eq!(live.turn().await.0, "echo: hello");
}

#[tokio::test]
async fn cancelling_ends_the_turn_and_the_requests_it_left_open() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("run it");
    let request = live.permission().await;
    live.commands.send(EngineCommand::Cancel).unwrap();
    let (_, reason, error) = live.turn().await;
    assert_eq!(reason, StopReason::Failed("interrupted".into()));
    assert_eq!(error, None);

    // An answer that arrives after the turn is nobody's.
    let _ = request.respond.send(PermissionAnswer::Allow);
    live.prompt("hello again");
    assert_eq!(live.turn().await.0, "echo: hello again");
}

#[tokio::test]
async fn a_turn_the_model_refuses_says_so() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("refuse this");
    let (_, reason, error) = live.turn().await;
    assert_eq!(reason, StopReason::Failed("refusal".into()));
    assert_eq!(error.as_deref(), Some("The model declined to continue."));
}

#[tokio::test]
async fn a_saved_session_is_resumed_and_a_lost_one_fails_the_launch() {
    let resumed = LaunchConfig {
        resume: Some("sess-9".into()),
        ..LaunchConfig::default()
    };
    let mut live = launch(resumed).await.unwrap();
    live.prompt("hello");
    let EngineOutput::Event(AgentEvent::SessionStarted { session_id }) = live.next().await else {
        panic!("the session is named first");
    };
    assert_eq!(session_id, "sess-9");

    for (session, says) in [
        ("missing", "Session not found"),
        ("signed-out", "agy login"),
    ] {
        let lost = LaunchConfig {
            resume: Some(session.into()),
            ..LaunchConfig::default()
        };
        let error = launch(lost).await.err().expect("the launch fails");
        assert!(error.to_string().contains(says), "{error}");
    }
}

#[tokio::test]
async fn the_model_and_effort_are_session_options_and_go_back_to_what_it_opened_on() {
    let picked = LaunchConfig {
        model: Some("gemini-fast".into()),
        effort: Some("low".into()),
        ..LaunchConfig::default()
    };
    let mut live = launch(picked).await.unwrap();
    live.prompt("settings");
    assert_eq!(live.turn().await.0, "model=gemini-fast effort=low");

    live.commands.send(EngineCommand::SetModel(None)).unwrap();
    live.commands
        .send(EngineCommand::SetEffort(Some("bogus".into())))
        .unwrap();
    live.prompt("settings");
    assert_eq!(live.turn().await.0, "model=gemini-default effort=low");
}

#[test]
fn each_model_is_listed_once_without_its_thinking_level() {
    let listed = "Fetching available models...\n\
        gemini-4-neon-high\tGemini 4 Neon (High)\n\
        gemini-4-neon-xhigh\tGemini 4 Neon (XHigh)\n\
        gemini-4-carbon-medium\tGemini 4 Carbon (Medium)\n\
        gemini-pro-orchestrator\tOrchestrator (Carbon)\n\
        claude-opus-5-5-low\tClaude Opus 5.5 (Low)\n";
    let models: Vec<(String, String)> = models_from(listed)
        .into_iter()
        .map(|model| (model.id, model.label))
        .collect();
    let expected = [
        ("gemini-4-neon", "Gemini 4 Neon"),
        ("gemini-4-carbon", "Gemini 4 Carbon"),
        ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
        ("claude-opus-5-5", "Claude Opus 5.5"),
    ];
    assert_eq!(
        models,
        expected.map(|(id, label)| (id.to_string(), label.to_string()))
    );
}
