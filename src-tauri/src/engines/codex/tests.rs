use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use tokio::time::timeout;

use super::*;
use crate::engines::{HostToolCall, ToolCallStatus};

/// Codex engines whose `codex` on PATH is the mock app server.
fn mock_codex() -> (CodexEngines, tempfile::TempDir) {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/engines/codex/mock_codex.py");
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("codex");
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
    (CodexEngines::new(Arc::new(RwLock::new(env))), dir)
}

fn host_tools() -> HostToolsConfig {
    HostToolsConfig {
        server_name: "cormux".into(),
        allowed: vec!["get_thread".into()],
        disallowed: vec!["attach_entity".into()],
        instructions: String::new(),
    }
}

/// A running session, and what it has reported. The host's tools are answered as it reads.
struct Live {
    commands: mpsc::UnboundedSender<EngineCommand>,
    output: mpsc::UnboundedReceiver<EngineOutput>,
    _dir: tempfile::TempDir,
}

async fn launch(config: LaunchConfig) -> Result<Live> {
    let (engines, dir) = mock_codex();
    let (sender, mut output) = mpsc::unbounded_channel();
    let config = LaunchConfig {
        cwd: dir.path().to_path_buf(),
        host_tools: Some(host_tools()),
        ..config
    };
    let launching = engines.launch(config, sender);
    tokio::pin!(launching);
    // The handshake lists the host's tools before the launch returns.
    let handle = loop {
        tokio::select! {
            handle = &mut launching => break handle?,
            Some(reported) = output.recv() => {
                if let EngineOutput::HostTool(call) = reported {
                    serve(call);
                }
            }
        }
    };
    Ok(Live {
        commands: handle.commands,
        output,
        _dir: dir,
    })
}

fn serve(call: HostToolCall) {
    let method = call.message["method"].as_str().unwrap_or_default();
    let result = match method {
        "tools/list" => json!({ "tools": [
            { "name": "get_thread", "description": "Reads a thread.", "inputSchema": { "type": "object" } },
            { "name": "create_thread", "description": "Starts a thread.", "inputSchema": { "type": "object" } },
            { "name": "attach_entity", "description": "Attaches.", "inputSchema": { "type": "object" } },
        ]}),
        _ => json!({ "content": [{
            "type": "text",
            "text": format!("{} for {}", call.message["params"]["name"], call.message["params"]["arguments"]["id"]),
        }]}),
    };
    let _ = call
        .respond
        .send(json!({ "jsonrpc": "2.0", "id": 1, "result": result }));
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
    async fn turn(&mut self) -> (String, StopReason, Option<String>, bool) {
        let mut said = String::new();
        loop {
            match self.next().await {
                EngineOutput::Event(AgentEvent::MessageChunk { text, .. }) => said.push_str(&text),
                EngineOutput::TurnEnded {
                    stop_reason,
                    error,
                    next_queued,
                } => return (said.trim().to_string(), stop_reason, error, next_queued),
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
    assert_eq!(session_id, "thr-1");
    let mut usage = None;
    let mut said = String::new();
    loop {
        match live.next().await {
            EngineOutput::Event(AgentEvent::MessageChunk { text, .. }) => said.push_str(&text),
            EngineOutput::Usage {
                used_tokens,
                context_size,
                ..
            } => usage = Some((used_tokens, context_size)),
            EngineOutput::TurnEnded {
                stop_reason,
                next_queued,
                ..
            } => {
                assert_eq!(stop_reason, StopReason::EndTurn);
                assert!(!next_queued);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(said.trim(), "echo: hello there");
    assert_eq!(usage, Some((1200, 258400)));
}

#[tokio::test]
async fn a_command_waits_for_approval_and_runs_or_not_as_answered() {
    for (answer, said, status) in [
        (PermissionAnswer::Allow, "ran it", ToolCallStatus::Completed),
        (
            PermissionAnswer::Deny {
                message: "no".into(),
            },
            "declined",
            ToolCallStatus::Failed,
        ),
    ] {
        let mut live = launch(LaunchConfig::default()).await.unwrap();
        live.prompt("run it");
        let request = live.permission().await;
        assert_eq!(request.tool, "Shell");
        assert_eq!(request.tool_call_id.as_deref(), Some("cmd-1"));
        assert_eq!(request.detail.as_deref(), Some("ls -la"));
        request.respond.send(answer).unwrap();

        let mut ended = None;
        let mut reply = String::new();
        loop {
            match live.next().await {
                EngineOutput::Event(AgentEvent::ToolCallUpdate { status, .. }) => ended = status,
                EngineOutput::Event(AgentEvent::MessageChunk { text, .. }) => reply.push_str(&text),
                EngineOutput::TurnEnded { .. } => break,
                _ => {}
            }
        }
        assert_eq!(ended, Some(status));
        assert_eq!(reply.trim(), said);
    }
}

#[tokio::test]
async fn the_hosts_tools_run_unasked_only_when_allowed() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("tool get_thread");
    let (said, ..) = live.turn().await;
    assert_eq!(said, r#"tool said: "get_thread" for "t9" ok=True"#);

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
    let (said, ..) = live.turn().await;
    assert_eq!(said, r#"tool said: "create_thread" for "t9" ok=True"#);

    live.prompt("tool create_thread");
    let request = live.permission().await;
    let refusal = PermissionAnswer::Deny {
        message: "Not now".into(),
    };
    request.respond.send(refusal).unwrap();
    let (said, ..) = live.turn().await;
    assert_eq!(said, "tool said: Not now ok=False");
}

#[tokio::test]
async fn a_prompt_sent_mid_turn_joins_that_turn() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("slow start");
    live.prompt("and this");
    let (said, reason, _, next_queued) = live.turn().await;
    assert_eq!(said, "steered: and this");
    assert_eq!(reason, StopReason::EndTurn);
    assert!(!next_queued);
}

#[tokio::test]
async fn a_prompt_that_misses_its_turn_starts_the_next() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("racy start");
    live.prompt("too late");
    let (said, _, _, next_queued) = live.turn().await;
    assert_eq!(said, "");
    assert!(next_queued, "the missed prompt is still to be answered");
    let (said, _, _, next_queued) = live.turn().await;
    assert_eq!(said, "echo: too late");
    assert!(!next_queued);
}

#[tokio::test]
async fn cancelling_interrupts_the_turn() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("slow start");
    live.commands.send(EngineCommand::Cancel).unwrap();
    let (_, reason, error, next_queued) = live.turn().await;
    assert_eq!(reason, StopReason::Failed("interrupted".into()));
    assert_eq!(error, None);
    assert!(!next_queued);

    live.prompt("hello again");
    assert_eq!(live.turn().await.0, "echo: hello again");
}

#[tokio::test]
async fn a_failed_turn_says_why() {
    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("fail now");
    let (_, reason, error, _) = live.turn().await;
    assert_eq!(reason, StopReason::Failed("error".into()));
    assert_eq!(error.as_deref(), Some("You've hit your usage limit."));
}

#[tokio::test]
async fn a_saved_session_is_resumed_and_a_lost_one_fails_the_launch() {
    let resumed = LaunchConfig {
        resume: Some("thr-9".into()),
        ..LaunchConfig::default()
    };
    let mut live = launch(resumed).await.unwrap();
    live.prompt("hello");
    let EngineOutput::Event(AgentEvent::SessionStarted { session_id }) = live.next().await else {
        panic!("the session is named first");
    };
    assert_eq!(session_id, "thr-9");

    let lost = LaunchConfig {
        resume: Some("missing".into()),
        ..LaunchConfig::default()
    };
    let error = launch(lost).await.err().expect("the launch fails");
    assert!(error.to_string().contains("no rollout found"), "{error}");
}

#[tokio::test]
async fn the_model_and_effort_go_with_the_turn_and_back_to_the_catalogs_default() {
    let picked = LaunchConfig {
        model: Some("gpt-small".into()),
        effort: Some("high".into()),
        ..LaunchConfig::default()
    };
    let mut live = launch(picked).await.unwrap();
    live.prompt("settings");
    assert_eq!(live.turn().await.0, "model=gpt-small effort=high");

    live.commands.send(EngineCommand::SetModel(None)).unwrap();
    live.commands.send(EngineCommand::SetEffort(None)).unwrap();
    live.prompt("settings");
    assert_eq!(live.turn().await.0, "model=gpt-big effort=medium");

    let mut live = launch(LaunchConfig::default()).await.unwrap();
    live.prompt("settings");
    assert_eq!(live.turn().await.0, "model=None effort=None");
}

#[test]
fn the_catalog_lists_what_the_picker_offers_and_the_defaults() {
    let catalog = Catalog::from(&json!({ "data": [
        { "id": "a", "displayName": "A", "isDefault": true, "hidden": false, "defaultReasoningEffort": "medium" },
        { "id": "b", "displayName": "B", "isDefault": false, "hidden": true, "defaultReasoningEffort": "low" },
    ]}));
    assert_eq!(
        catalog.options,
        [ModelOption {
            id: "a".into(),
            label: "A".into()
        }]
    );
    assert_eq!(catalog.default_model.as_deref(), Some("a"));
    assert_eq!(catalog.default_efforts["b"], "low");
}

#[test]
fn a_tool_result_carries_the_hosts_text_and_whether_it_failed() {
    let ok = json!({ "result": { "content": [{ "type": "text", "text": "done" }] } });
    assert_eq!(host_result(&ok), tool_result("done", true));
    let failed = json!({ "result": { "content": [{ "type": "text", "text": "no such thread" }], "isError": true } });
    assert_eq!(host_result(&failed), tool_result("no such thread", false));
    let refused = json!({ "error": { "code": -32603, "message": "Cormux is not answering" } });
    assert_eq!(
        host_result(&refused),
        tool_result("Cormux is not answering", false)
    );
}
