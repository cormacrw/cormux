use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::RwLock;

use super::fake::FakeEngines;
use super::*;
use crate::approvals::Answer;
use crate::bus::Bus;
use crate::engines::{ClaudeEngines, ToolRole};
use crate::model::{ApprovalPayload, StopReason, ThreadRole, WorkspaceKind};
use crate::shell_env::ShellEnv;
use crate::store::types::{RepoRecord, ThreadRow, WorkspaceRow};
use crate::transcript::{StreamedEvent, TranscriptEvent};

const W: &str = "w1";

struct Setup {
    runtime: ThreadRuntime,
    store: Store,
    transcript: Transcript,
    approvals: Arc<ApprovalBroker>,
    turn_ends: broadcast::Receiver<TurnEnd>,
}

/// A runtime over `engines`, with one workspace in the temp folder for its threads.
fn setup(engines: Arc<dyn Engines>) -> Setup {
    setup_briefed(
        engines,
        Arc::new(|workspace, _, resuming| SessionBrief {
            instructions: format!("{} resuming={resuming}", workspace.id),
            first_prompt_note: None,
        }),
    )
}

fn setup_briefed(engines: Arc<dyn Engines>, brief: BriefFor) -> Setup {
    let store = Store::in_memory().unwrap();
    store
        .upsert_repo(&RepoRecord {
            id: "r1".into(),
            path: "/tmp/app".into(),
            name: "app".into(),
            default_branch: "main".into(),
            setup_commands: String::new(),
            copy_paths: String::new(),
            run_command: None,
            single_instance: false,
            thumbnail: None,
        })
        .unwrap();
    let worktree = std::env::temp_dir();
    store
        .insert_workspace(&WorkspaceRow::new(
            WorkspaceKind::Lead,
            W,
            "r1",
            "Work",
            "feat/x",
            "main",
            worktree.display().to_string(),
        ))
        .unwrap();
    let transcript = Transcript::new(store.clone());
    let approvals = Arc::new(ApprovalBroker::new(
        store.clone(),
        transcript.clone(),
        Bus::default(),
    ));
    let runtime = ThreadRuntime::new(RuntimeParts {
        engines,
        approvals: approvals.clone(),
        store: store.clone(),
        transcript: transcript.clone(),
        workspaces: Workspaces::new(store.clone()),
        host_tools: Arc::new(|settings, _thread| HostToolsConfig {
            server_name: "host".into(),
            disallowed: if settings.run_everything {
                vec!["attach".into()]
            } else {
                Vec::new()
            },
            ..HostToolsConfig::default()
        }),
        brief,
    });
    let turn_ends = runtime.turn_ends();
    Setup {
        runtime,
        store,
        transcript,
        approvals,
        turn_ends,
    }
}

fn add_thread(store: &Store, id: &str, status: &str, session: Option<&str>) {
    store
        .upsert_thread(&ThreadRow {
            id: id.into(),
            workspace_id: W.into(),
            title: "Lead".into(),
            role: Some(ThreadRole::Lead),
            engine: "claude".into(),
            session_id: session.map(str::to_string),
            status: crate::model::ThreadStatus::parse(status),
            used_tokens: None,
            context_size: None,
            cost_usd: None,
            retired: false,
            parent_thread_id: None,
            started_by_thread_id: None,
        })
        .unwrap();
}

/// Claude engines whose `claude` on PATH is the mock CLI.
fn mock_claude() -> (Arc<dyn Engines>, tempfile::TempDir) {
    use std::os::unix::fs::PermissionsExt;
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/engines/claude/mock_claude.py");
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("claude");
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
    (
        Arc::new(ClaudeEngines::new(Arc::new(RwLock::new(env)))),
        dir,
    )
}

async fn next_event(events: &mut broadcast::Receiver<StreamedEvent>) -> TranscriptEvent {
    loop {
        let streamed = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .expect("an event within 10s")
            .unwrap();
        if !matches!(streamed.event, TranscriptEvent::Lagged(_)) {
            return streamed.event;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn stop_returns_as_soon_as_the_engine_is_down() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", None);
    let mut engine = fake.engine("t1");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    tokio::spawn(async move {
        while let Some(command) = engine.recv().await {
            if matches!(command, EngineCommand::Shutdown) {
                break;
            }
        }
    });
    let started = tokio::time::Instant::now();
    setup
        .runtime
        .stop(&setup.runtime.operation("t1").await)
        .await
        .unwrap();
    assert!(
        started.elapsed() < super::fake::STOPS_WITHIN,
        "stop waited out its grace"
    );
    assert!(!setup.runtime.has_thread("t1"));
}

#[tokio::test]
async fn only_a_quiet_resumable_idle_engine_is_reaped() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    let mut engines = Vec::new();
    for (id, status, session) in [
        ("idle", "idle", Some("s")),
        ("running", "running", Some("s")),
        ("paused", "paused", Some("s")),
        ("asking", "idle", Some("s")),
        ("fresh", "idle", None),
    ] {
        add_thread(&setup.store, id, status, session);
        engines.push(fake.engine(id));
        setup
            .runtime
            .ensure(&setup.runtime.operation(id).await, W)
            .await
            .unwrap();
    }
    setup
        .store
        .insert_pending_approval("a1", "asking", "edit", &ApprovalPayload::titled("Edit"))
        .unwrap();

    assert!(setup.runtime.reap_idle(Duration::from_secs(60)).is_empty());
    assert_eq!(
        setup.runtime.reap_idle(Duration::ZERO),
        vec!["idle".to_string()]
    );
    assert!(!setup.runtime.has_thread("idle"));
    assert!(setup.runtime.has_thread("running"));
}

#[tokio::test]
async fn an_engine_is_not_reaped_in_the_middle_of_its_threads_operation() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", Some("s"));
    let _engine = fake.engine("t1");
    let op = setup.runtime.operation("t1").await;
    setup.runtime.ensure(&op, W).await.unwrap();

    assert!(setup.runtime.reap_idle(Duration::ZERO).is_empty());
    drop(op);
    assert_eq!(setup.runtime.reap_idle(Duration::ZERO), vec!["t1"]);
}

#[tokio::test]
async fn a_thread_never_picked_a_model_starts_on_the_last_one_picked_and_keeps_it() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", None);
    let runtime = &setup.runtime;
    let shown = |models: ThreadModels| models.current;

    // Nothing picked yet: the engine's newest.
    assert_eq!(
        shown(runtime.thread_models("t1").await.unwrap()).as_deref(),
        Some("claude-fable-5-2")
    );
    runtime
        .picked_model(EngineKind::Claude, "claude-sonnet-5-5")
        .unwrap();
    assert_eq!(
        shown(runtime.engine_models(EngineKind::Claude).await).as_deref(),
        Some("claude-sonnet-5-5")
    );
    // Another engine's threads are untouched by it.
    assert_ne!(
        shown(runtime.engine_models(EngineKind::Codex).await).as_deref(),
        Some("claude-sonnet-5-5")
    );

    runtime
        .ensure(&runtime.operation("t1").await, W)
        .await
        .unwrap();
    let launched = fake.launches().remove(0);
    assert_eq!(launched.model.as_deref(), Some("claude-sonnet-5-5"));

    // A later pick elsewhere doesn't move a thread that has started.
    runtime
        .picked_model(EngineKind::Claude, "claude-haiku-5-5")
        .unwrap();
    assert_eq!(
        shown(runtime.thread_models("t1").await.unwrap()).as_deref(),
        Some("claude-sonnet-5-5")
    );
}

#[tokio::test]
async fn a_session_starts_with_the_threads_choices_and_the_host_tools_its_settings_allow() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", Some("sess-9"));
    setup.store.set_thread_model("t1", Some("opus")).unwrap();
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();

    let launched = fake.launches().remove(0);
    assert_eq!(launched.resume.as_deref(), Some("sess-9"));
    // Saved before models were named by version.
    assert_eq!(launched.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(launched.instructions, "w1 resuming=true");
    let tools = launched.host_tools.unwrap();
    assert_eq!(tools.server_name, "host");
    assert!(tools.disallowed.is_empty());

    Settings {
        run_everything: true,
        ..Settings::default()
    }
    .save(&setup.store);
    setup
        .runtime
        .start(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let relaunched = fake.launches().remove(1);
    assert_eq!(relaunched.host_tools.unwrap().disallowed, ["attach"]);
}

#[tokio::test]
async fn host_tool_calls_wait_for_the_server_with_their_thread() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let (respond, replied) = tokio::sync::oneshot::channel();
    fake.report(
        "t1",
        EngineOutput::HostTool(HostToolCall {
            server: "host".into(),
            message: serde_json::json!({ "id": 1, "method": "ping" }),
            respond,
        }),
    );

    let mut requests = setup.runtime.take_host_requests().unwrap();
    assert!(setup.runtime.take_host_requests().is_none(), "one server");
    let request = requests.recv().await.unwrap();
    assert_eq!(request.thread_id, "t1");
    request
        .call
        .respond
        .send(serde_json::json!({ "ok": true }))
        .unwrap();
    assert_eq!(replied.await.unwrap()["ok"], true);
}

#[tokio::test]
async fn a_turn_end_drops_its_approvals_and_is_reported_once() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let mut events = setup.transcript.subscribe("t1");

    let (respond, answered) = tokio::sync::oneshot::channel();
    fake.report(
        "t1",
        EngineOutput::Permission(PermissionRequest {
            id: "p1".into(),
            tool_call_id: Some("toolu_1".into()),
            tool: "Bash".into(),
            role: ToolRole::Command {
                command: "ls".into(),
                description: None,
            },
            detail: Some("ls".into()),
            questions: Vec::new(),
            respond,
        }),
    );
    let saved = loop {
        let streamed = events.recv().await.unwrap();
        if let TranscriptEvent::Host(HostEvent::Permission { .. }) = streamed.event {
            break streamed.seq;
        }
    };
    assert!(saved.is_some(), "a pending approval is in the transcript");
    assert_eq!(
        setup
            .store
            .pending_approvals_for_thread("t1")
            .unwrap()
            .len(),
        1
    );

    fake.report(
        "t1",
        EngineOutput::TurnEnded {
            stop_reason: StopReason::EndTurn,
            error: None,
            next_queued: false,
        },
    );
    assert_eq!(setup.turn_ends.recv().await.unwrap().thread_id, "t1");
    assert!(answered.await.is_err(), "the engine stopped waiting");
    assert!(
        setup
            .store
            .pending_approvals_for_thread("t1")
            .unwrap()
            .is_empty()
    );
    assert!(setup.turn_ends.try_recv().is_err());
}

fn permission(
    id: &str,
) -> (
    PermissionRequest,
    tokio::sync::oneshot::Receiver<PermissionAnswer>,
) {
    let (respond, answered) = tokio::sync::oneshot::channel();
    let request = PermissionRequest {
        id: id.into(),
        tool_call_id: None,
        tool: "Bash".into(),
        role: ToolRole::Command {
            command: "ls".into(),
            description: None,
        },
        detail: Some("ls".into()),
        questions: Vec::new(),
        respond,
    };
    (request, answered)
}

fn turn_end() -> EngineOutput {
    EngineOutput::TurnEnded {
        stop_reason: StopReason::EndTurn,
        error: None,
        next_queued: false,
    }
}

/// Bug: New session discards the engine without waiting, and its late end cancelled every
/// approval on the thread, the new engine's included, leaving that CLI waiting for good.
#[tokio::test(start_paused = true)]
async fn an_engine_shut_down_on_purpose_reports_no_end_and_leaves_its_successors_approvals() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let old = fake.output("t1");
    let (asked, _old_answer) = permission("p1");
    old.send(EngineOutput::Permission(asked)).unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;

    setup
        .runtime
        .discard(&setup.runtime.operation("t1").await)
        .unwrap();
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let (asked, mut answered) = permission("p2");
    fake.report("t1", EngineOutput::Permission(asked));
    tokio::time::sleep(Duration::from_millis(10)).await;
    old.send(turn_end()).unwrap();
    drop(old);
    tokio::time::sleep(Duration::from_millis(10)).await;

    assert!(
        setup.turn_ends.try_recv().is_err(),
        "no end from the old engine"
    );
    let pending: Vec<String> = setup
        .store
        .pending_approvals_for_thread("t1")
        .unwrap()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(pending, ["p2"], "the old engine's request went with it");
    assert!(answered.try_recv().is_err(), "still waiting on the user");
    setup.approvals.resolve("p2", Answer::Approve).unwrap();
    assert!(matches!(answered.await, Ok(PermissionAnswer::Allow)));
}

/// Bug: a failed read reports a turn end and then closes the output, which read as a second end.
#[tokio::test(start_paused = true)]
async fn a_turn_end_then_the_output_closing_is_one_end() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    setup
        .runtime
        .prompt(&setup.runtime.operation("t1").await, "go")
        .unwrap();
    let output = fake.output("t1");
    fake.hang_up("t1");

    output.send(turn_end()).unwrap();
    drop(output);
    tokio::time::sleep(Duration::from_millis(10)).await;

    let end = setup.turn_ends.try_recv().unwrap();
    assert!(!end.interrupted);
    assert!(setup.runtime.is_current("t1", end.engine));
    assert!(setup.turn_ends.try_recv().is_err(), "one end");
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_cancelled_turn_says_it_was_interrupted_once() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    setup
        .runtime
        .cancel(&setup.runtime.operation("t1").await)
        .unwrap();
    fake.report("t1", turn_end());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(
        !setup.turn_ends.try_recv().unwrap().interrupted,
        "nothing was open to interrupt"
    );

    setup
        .runtime
        .prompt(&setup.runtime.operation("t1").await, "go")
        .unwrap();
    setup
        .runtime
        .cancel(&setup.runtime.operation("t1").await)
        .unwrap();
    setup
        .runtime
        .prompt(&setup.runtime.operation("t1").await, "continue")
        .unwrap();
    fake.report("t1", turn_end());
    fake.report("t1", turn_end());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(setup.turn_ends.try_recv().unwrap().interrupted);
    assert!(!setup.turn_ends.try_recv().unwrap().interrupted);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_never_launched_reports_no_turn_end() {
    let mut setup = setup(Arc::new(FakeEngines::default()));
    setup
        .store
        .insert_workspace(&WorkspaceRow::new(
            WorkspaceKind::Lead,
            "gone",
            "r1",
            "Gone",
            "feat/gone",
            "main",
            "/nonexistent/cormux-worktree",
        ))
        .unwrap();
    add_thread(&setup.store, "t1", "idle", None);
    setup
        .store
        .insert_pending_approval("a1", "t1", "edit", &ApprovalPayload::titled("Edit"))
        .unwrap();

    assert!(
        setup
            .runtime
            .ensure(&setup.runtime.operation("t1").await, "gone")
            .await
            .is_err()
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(setup.turn_ends.try_recv().is_err());
    assert_eq!(
        setup
            .store
            .pending_approvals_for_thread("t1")
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn each_turns_cost_adds_to_the_threads_total() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let mut events = setup.transcript.subscribe("t1");
    for cost in [0.25, 0.5] {
        fake.report(
            "t1",
            EngineOutput::Usage {
                used_tokens: 10,
                context_size: 100,
                turn_cost_usd: Some(cost),
                tokens: None,
            },
        );
        next_event(&mut events).await;
    }
    let thread = setup.store.thread_by_id("t1").unwrap().unwrap();
    assert_eq!(thread.cost_usd, Some(0.75));
}

#[tokio::test]
async fn questions_wait_for_answers_even_with_auto_approve_on() {
    let (engines, _shim) = mock_claude();
    let setup = setup(engines);
    add_thread(&setup.store, "t-ask", "idle", None);
    Settings {
        run_everything: true,
        ..Settings::default()
    }
    .save(&setup.store);
    let mut events = setup.transcript.subscribe("t-ask");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t-ask").await, W)
        .await
        .unwrap();
    setup
        .runtime
        .prompt(&setup.runtime.operation("t-ask").await, "ask me something")
        .unwrap();
    let id = loop {
        if let TranscriptEvent::Host(HostEvent::Permission {
            id, auto_approved, ..
        }) = next_event(&mut events).await
        {
            assert!(!auto_approved);
            break id;
        }
    };

    let row = setup.store.get_approval(&id).unwrap().unwrap();
    assert_eq!(row.tool, crate::approvals::QUESTION_TOOL);
    assert_eq!(row.payload.unwrap().questions[0].question, "Which colour?");

    let answers = std::collections::BTreeMap::from([(
        "Which colour?".to_string(),
        "Green, my own".to_string(),
    )]);
    setup
        .approvals
        .resolve(&id, Answer::Answers(answers))
        .unwrap();

    // The mock echoes the decision back as a message.
    let mut reply = String::new();
    loop {
        match next_event(&mut events).await {
            TranscriptEvent::Agent(AgentEvent::MessageChunk { text, .. }) => reply.push_str(&text),
            TranscriptEvent::Host(HostEvent::TurnEnd { .. }) => break,
            TranscriptEvent::Host(HostEvent::EngineExited) => panic!("exited early"),
            _ => {}
        }
    }
    setup
        .runtime
        .stop(&setup.runtime.operation("t-ask").await)
        .await
        .unwrap();
    let echoed: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(echoed["behavior"], "allow");
    assert_eq!(
        echoed["updatedInput"]["answers"]["Which colour?"],
        "Green, my own"
    );
}

#[tokio::test]
async fn a_turn_ends_only_after_its_background_agents_do() {
    let (engines, _shim) = mock_claude();
    let mut setup = setup(engines);
    add_thread(&setup.store, "t-bg", "idle", None);
    let mut events = setup.transcript.subscribe("t-bg");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t-bg").await, W)
        .await
        .unwrap();
    setup
        .runtime
        .prompt(&setup.runtime.operation("t-bg").await, "background agent")
        .unwrap();
    // The mock reports the turn's result while its agent runs, then the agent's follow-up
    // turn starts a session of its own: the turn ends after that, not at the first result.
    let mut sessions = 0;
    loop {
        match next_event(&mut events).await {
            TranscriptEvent::Agent(AgentEvent::SessionStarted { .. }) => sessions += 1,
            TranscriptEvent::Host(HostEvent::TurnEnd { .. }) => break,
            _ => {}
        }
    }
    assert_eq!(sessions, 2, "turn ended with an agent still running");
    let thread_id = tokio::time::timeout(Duration::from_secs(10), setup.turn_ends.recv())
        .await
        .expect("turn end within 10s")
        .unwrap();
    assert_eq!(thread_id.thread_id, "t-bg");
    assert!(setup.turn_ends.try_recv().is_err(), "one turn end");
}

#[tokio::test]
async fn a_turn_that_ends_before_the_cli_takes_the_next_prompt_says_one_is_queued() {
    let (engines, _shim) = mock_claude();
    let mut setup = setup(engines);
    add_thread(&setup.store, "t-q", "idle", None);
    setup
        .runtime
        .ensure(&setup.runtime.operation("t-q").await, W)
        .await
        .unwrap();

    setup
        .runtime
        .prompt(&setup.runtime.operation("t-q").await, "slow work")
        .unwrap();
    setup
        .runtime
        .prompt(&setup.runtime.operation("t-q").await, "also this")
        .unwrap();

    let mut next_end = async || {
        tokio::time::timeout(Duration::from_secs(10), setup.turn_ends.recv())
            .await
            .expect("turn end within 10s")
            .unwrap()
    };
    let first = next_end().await;
    assert!(first.queued && !first.interrupted, "{first:?}");
    let second = next_end().await;
    assert!(!second.queued, "{second:?}");
    setup
        .runtime
        .stop(&setup.runtime.operation("t-q").await)
        .await
        .unwrap();
}

#[tokio::test]
async fn claude_mock_prompt_permission_and_cancel() {
    let (engines, _shim) = mock_claude();
    let setup = setup(engines);
    add_thread(&setup.store, "t1", "idle", None);
    let mut events = setup.transcript.subscribe("t1");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    setup
        .runtime
        .prompt(
            &setup.runtime.operation("t1").await,
            "first: run echo spike-ok",
        )
        .unwrap();

    let permission_id = loop {
        if let TranscriptEvent::Host(HostEvent::Permission { id, role, tool, .. }) =
            next_event(&mut events).await
        {
            assert_eq!(tool, "Bash");
            assert!(
                matches!(role, ToolRole::Command { command, .. } if command == "echo spike-ok")
            );
            break id;
        }
    };
    setup
        .approvals
        .resolve(&permission_id, Answer::Approve)
        .unwrap();
    loop {
        match next_event(&mut events).await {
            TranscriptEvent::Host(HostEvent::TurnEnd { stop_reason, .. }) => {
                assert_eq!(stop_reason, StopReason::EndTurn);
                break;
            }
            TranscriptEvent::Host(HostEvent::EngineExited) => panic!("exited early"),
            _ => {}
        }
    }
    assert_eq!(
        setup.store.thread_session("t1").unwrap().as_deref(),
        Some("sess-1")
    );

    setup
        .runtime
        .prompt(&setup.runtime.operation("t1").await, "second: count slowly")
        .unwrap();
    setup
        .runtime
        .cancel(&setup.runtime.operation("t1").await)
        .unwrap();
    loop {
        if let TranscriptEvent::Host(HostEvent::TurnEnd { stop_reason, .. }) =
            next_event(&mut events).await
        {
            assert_ne!(stop_reason, StopReason::EndTurn);
            break;
        }
    }
    setup
        .runtime
        .stop(&setup.runtime.operation("t1").await)
        .await
        .unwrap();
}

/// Starts a real Haiku session and has it launch one background agent, returning the
/// session's events once they begin.
async fn live_background_agent(thread_id: &str) -> (Setup, broadcast::Receiver<StreamedEvent>) {
    let engines = Arc::new(ClaudeEngines::new(Arc::new(RwLock::new(ShellEnv::new()))));
    let setup = setup(engines);
    add_thread(&setup.store, thread_id, "idle", None);
    setup
        .store
        .set_thread_model(thread_id, Some("haiku"))
        .unwrap();
    Settings {
        run_everything: true,
        ..Settings::default()
    }
    .save(&setup.store);
    let events = setup.transcript.subscribe(thread_id);
    setup
        .runtime
        .ensure(&setup.runtime.operation(thread_id).await, W)
        .await
        .unwrap();
    setup
        .runtime
        .prompt(
            &setup.runtime.operation(thread_id).await,
            "Use the Agent tool with run_in_background set to true and subagent_type \
             general-purpose. Its prompt: run the Bash command \
             `python3 -c \"import time; time.sleep(15)\"` in the foreground, then reply ok. \
             Once it is launched, end your turn with the single word launched.",
        )
        .unwrap();
    (setup, events)
}

async fn next_live_event(events: &mut broadcast::Receiver<StreamedEvent>) -> TranscriptEvent {
    loop {
        let streamed = tokio::time::timeout(Duration::from_secs(120), events.recv())
            .await
            .expect("an event within 120s")
            .unwrap();
        if !matches!(streamed.event, TranscriptEvent::Lagged(_)) {
            return streamed.event;
        }
    }
}

/// Needs a signed-in `claude` on PATH, and spends a few small Haiku turns.
#[tokio::test]
#[ignore = "needs a signed-in `claude`; cargo test -- --ignored live_claude"]
async fn live_claude_holds_the_turn_for_a_background_agent() {
    let (setup, mut events) = live_background_agent("live-bg").await;
    let mut agent = None;
    let mut agent_finished = false;
    loop {
        match next_live_event(&mut events).await {
            TranscriptEvent::Agent(AgentEvent::ToolCall {
                id,
                role: ToolRole::Subagent { .. },
                ..
            }) => {
                agent = Some(id);
            }
            TranscriptEvent::Agent(AgentEvent::ToolCallUpdate { id, status, .. })
                if Some(&id) == agent.as_ref() && status.is_some() =>
            {
                agent_finished = true;
            }
            TranscriptEvent::Host(HostEvent::TurnEnd { .. }) => break,
            _ => {}
        }
    }
    setup
        .runtime
        .stop(&setup.runtime.operation("live-bg").await)
        .await
        .unwrap();
    assert!(agent.is_some(), "never launched an agent");
    assert!(agent_finished, "turn ended before its agent did");
}

/// Needs a signed-in `claude` on PATH, and spends a few small Haiku turns.
#[tokio::test]
#[ignore = "needs a signed-in `claude`; cargo test -- --ignored live_claude"]
async fn live_claude_stop_reaches_a_background_agent() {
    let (setup, mut events) = live_background_agent("live-stop").await;
    let mut agent = None;
    // The agent's first step means it is under way and the main turn is wrapping up.
    loop {
        match next_live_event(&mut events).await {
            TranscriptEvent::Agent(AgentEvent::ToolCall {
                id,
                role: ToolRole::Subagent { .. },
                ..
            }) => {
                agent = Some(id);
            }
            TranscriptEvent::Agent(AgentEvent::ToolCall { parent_id, .. })
                if parent_id.is_some() =>
            {
                break;
            }
            TranscriptEvent::Host(HostEvent::TurnEnd { .. }) => {
                panic!("turn ended before its agent did")
            }
            _ => {}
        }
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    setup
        .runtime
        .cancel(&setup.runtime.operation("live-stop").await)
        .unwrap();
    // A foreground sleep this long would still be going if nothing reached the agent.
    let stopped = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let TranscriptEvent::Agent(AgentEvent::ToolCallUpdate { id, status, .. }) =
                next_live_event(&mut events).await
                && Some(&id) == agent.as_ref()
                && status.is_some()
            {
                break;
            }
        }
    })
    .await;
    setup
        .runtime
        .stop(&setup.runtime.operation("live-stop").await)
        .await
        .unwrap();
    assert!(stopped.is_ok(), "the agent kept running after Stop");
}

/// The reason reaches the agent as its tool's answer; it isn't sent again as a prompt.
#[tokio::test]
async fn a_denial_reaches_the_engine_as_its_answer_and_nothing_else() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    let mut engine = fake.engine("t1");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();
    let mut events = setup.transcript.subscribe("t1");
    let (respond, answered) = tokio::sync::oneshot::channel();
    fake.report(
        "t1",
        EngineOutput::Permission(PermissionRequest {
            id: "p1".into(),
            tool_call_id: None,
            tool: "Bash".into(),
            role: ToolRole::Command {
                command: "rm -rf build".into(),
                description: None,
            },
            detail: None,
            questions: Vec::new(),
            respond,
        }),
    );
    while !matches!(
        events.recv().await.unwrap().event,
        TranscriptEvent::Host(HostEvent::Permission { .. })
    ) {}

    let reason = Some("keep the build folder".to_string());
    setup
        .approvals
        .resolve("p1", Answer::Deny { reason })
        .unwrap();

    assert_eq!(
        answered.await.unwrap(),
        PermissionAnswer::Deny {
            message: "keep the build folder".into()
        }
    );
    while let Ok(command) = engine.try_recv() {
        assert!(
            !matches!(command, EngineCommand::Prompt(_)),
            "the denial was sent again as a prompt"
        );
    }
}

/// The branch note is for the first message alone: in the system prompt, every request of the
/// session would carry it.
#[tokio::test]
async fn a_first_prompt_note_goes_ahead_of_the_first_prompt_only() {
    let fake = FakeEngines::default();
    let setup = setup_briefed(
        Arc::new(fake.clone()),
        Arc::new(|_, _, _| SessionBrief {
            instructions: "brief".into(),
            first_prompt_note: Some("<note>".into()),
        }),
    );
    add_thread(&setup.store, "t1", "idle", None);
    let op = setup.runtime.operation("t1").await;
    setup.runtime.ensure(&op, W).await.unwrap();
    let mut engine = fake.engine("t1");
    setup.runtime.prompt(&op, "Fix login".to_string()).unwrap();
    setup
        .runtime
        .prompt(&op, "And the footer".to_string())
        .unwrap();

    let mut prompts = Vec::new();
    while let Ok(command) = engine.try_recv() {
        if let EngineCommand::Prompt(prompt) = command {
            prompts.push(prompt.text);
        }
    }
    assert_eq!(prompts, ["<note>\n\nFix login", "And the footer"]);
    assert_eq!(fake.launches()[0].instructions, "brief");
}

/// Bug: a crash mid-turn was only streamed, so after a reload the turn never ended.
#[tokio::test]
async fn an_engine_that_exits_mid_turn_saves_the_end_and_one_between_turns_does_not() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    for thread in ["crashed", "quiet"] {
        add_thread(&setup.store, thread, "running", None);
        setup
            .runtime
            .ensure(&setup.runtime.operation(thread).await, W)
            .await
            .unwrap();
    }
    setup
        .runtime
        .prompt(&setup.runtime.operation("crashed").await, "go")
        .unwrap();

    fake.report("crashed", EngineOutput::Exited);
    fake.report("quiet", EngineOutput::Exited);
    let end = tokio::time::timeout(Duration::from_secs(5), setup.turn_ends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(end.thread_id, "crashed");
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert!(setup.store.last_seq_of_kind("crashed", "exit").unwrap() > 0);
    assert_eq!(setup.store.last_seq_of_kind("quiet", "exit").unwrap(), 0);
}

/// What the thread's transcript says about queued messages landing, in order, up to a turn end.
async fn landings_until_turn_end(events: &mut broadcast::Receiver<StreamedEvent>) -> Vec<Vec<i64>> {
    let mut landed = Vec::new();
    loop {
        match next_event(events).await {
            TranscriptEvent::Host(HostEvent::PromptsLanded { message_seqs }) => {
                landed.push(message_seqs)
            }
            TranscriptEvent::Host(HostEvent::TurnEnd { .. }) => return landed,
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn queued_messages_land_where_the_engine_takes_them_or_where_it_never_will() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "running", None);
    let mut events = setup.transcript.subscribe("t1");
    let runtime = &setup.runtime;
    runtime
        .ensure(&runtime.operation("t1").await, W)
        .await
        .unwrap();
    assert!(runtime.reports_takes("t1"), "a Claude thread");

    // The prompt that started the turn is taken first, and stands for no queued message.
    runtime
        .prompt(&runtime.operation("t1").await, "go")
        .unwrap();
    runtime
        .prompt_queued(&runtime.operation("t1").await, "also this", vec![7])
        .unwrap();
    fake.report("t1", EngineOutput::PromptTaken);
    fake.report("t1", EngineOutput::PromptTaken);
    tokio::time::sleep(Duration::from_millis(10)).await;
    // Interrupted before the engine took it in: it lands now.
    runtime
        .prompt_queued(&runtime.operation("t1").await, "and this", vec![9])
        .unwrap();
    runtime.cancel(&runtime.operation("t1").await).unwrap();
    fake.report("t1", turn_end());
    assert_eq!(
        landings_until_turn_end(&mut events).await,
        [vec![7], vec![9]]
    );

    // A turn that ends with nothing queued takes nothing more, so what waits lands with it.
    runtime
        .prompt_queued(&runtime.operation("t1").await, "late", vec![11])
        .unwrap();
    fake.report("t1", turn_end());
    assert_eq!(landings_until_turn_end(&mut events).await, [vec![11]]);
}

/// The usage log gets one row per turn, with what the turn spent and the kinds of tools it
/// called, and none of what it called them on.
#[tokio::test]
async fn a_turn_is_logged_with_its_tokens_and_tool_kinds_but_not_its_commands() {
    let fake = FakeEngines::default();
    let mut setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", None);
    setup
        .store
        .set_thread_model("t1", Some("claude-opus-5-5"))
        .unwrap();
    setup.store.set_thread_effort("t1", Some("high")).unwrap();
    let op = setup.runtime.operation("t1").await;
    setup.runtime.ensure(&op, W).await.unwrap();
    setup.runtime.prompt(&op, "do the secret thing").unwrap();
    drop(op);
    let command = |status| {
        EngineOutput::Event(AgentEvent::ToolCall {
            id: "call-1".into(),
            title: "cat ~/secret.txt".into(),
            role: ToolRole::Command {
                command: "cat ~/secret.txt".into(),
                description: None,
            },
            status,
            locations: vec!["/Users/me/secret.txt".into()],
            detail: None,
            hidden: false,
            parent_id: None,
        })
    };
    fake.report("t1", command(crate::engines::ToolCallStatus::InProgress));
    fake.report("t1", command(crate::engines::ToolCallStatus::Completed));
    fake.report(
        "t1",
        EngineOutput::Event(AgentEvent::ToolCall {
            id: "call-2".into(),
            title: "Search issues".into(),
            role: ToolRole::Mcp {
                server: "linear".into(),
                action: "search issues".into(),
            },
            status: crate::engines::ToolCallStatus::Completed,
            locations: Vec::new(),
            detail: Some("the query".into()),
            hidden: false,
            parent_id: None,
        }),
    );
    fake.report(
        "t1",
        EngineOutput::Event(AgentEvent::MessageChunk {
            role: crate::engines::MessageRole::Agent,
            text: "the secret reply".into(),
        }),
    );
    let tokens = crate::engines::TurnTokens {
        input: 12,
        output: 340,
        cache_read: 9000,
        cache_write: 800,
        reasoning: 0,
    };
    fake.report(
        "t1",
        EngineOutput::Usage {
            used_tokens: 10_152,
            context_size: 200_000,
            turn_cost_usd: Some(0.04),
            tokens: Some(tokens),
        },
    );
    fake.report("t1", turn_end());
    tokio::time::timeout(Duration::from_secs(10), setup.turn_ends.recv())
        .await
        .expect("turn end within 10s")
        .unwrap();

    let logged = setup.store.usage_events().unwrap();
    let turns: Vec<_> = logged
        .iter()
        .filter(|(kind, _)| kind == "turn_ended")
        .collect();
    assert_eq!(turns.len(), 1, "{logged:?}");
    let turn = &turns[0].1;
    assert_eq!(turn["thread_id"], "t1");
    assert_eq!(turn["repo"], "app");
    assert_eq!(turn["thread_role"], "lead");
    assert_eq!(turn["engine"], "claude");
    assert_eq!(turn["model"], "claude-opus-5-5");
    assert_eq!(turn["effort"], "high");
    assert_eq!(turn["outcome"], "completed");
    assert_eq!(turn["tokens"]["output"], 340);
    assert_eq!(turn["tokens"]["cache_read"], 9000);
    assert_eq!(turn["context_window"], 200_000);
    assert_eq!(turn["cost_usd"], 0.04);
    assert_eq!(turn["tool_calls"]["command"], 1, "one call, two updates");
    assert_eq!(turn["tool_calls"]["mcp"], 1);
    assert_eq!(turn["mcp_servers"]["linear"], 1);
    assert!(turn["first_output_ms"].is_u64());
    let all = serde_json::to_string(&logged).unwrap();
    for secret in ["secret", "the query", "search issues"] {
        assert!(!all.contains(secret), "{secret} leaked: {all}");
    }
}

/// Bug: the reaper held the engines' map across three store reads per engine, so a slow store
/// stalled every thread's prompts and sends (anything asking `has_thread`) until it finished.
#[tokio::test]
async fn the_reaper_reads_the_store_without_holding_every_threads_engine() {
    let fake = FakeEngines::default();
    let setup = setup(Arc::new(fake.clone()));
    add_thread(&setup.store, "t1", "idle", Some("s"));
    let _engine = fake.engine("t1");
    setup
        .runtime
        .ensure(&setup.runtime.operation("t1").await, W)
        .await
        .unwrap();

    let (held, hold) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let store = setup.store.clone();
    let holder = std::thread::spawn(move || {
        store
            .with_conn(|_| {
                held.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
            .unwrap();
    });
    hold.recv().unwrap();
    let runtime = setup.runtime.clone();
    let reaper = std::thread::spawn(move || runtime.reap_idle(Duration::ZERO));
    std::thread::sleep(Duration::from_millis(100));

    let (answered, answer) = std::sync::mpsc::channel();
    let runtime = setup.runtime.clone();
    std::thread::spawn(move || answered.send(runtime.has_thread("t1")).unwrap());
    let asked = answer.recv_timeout(Duration::from_secs(2));
    release.send(()).unwrap();
    holder.join().unwrap();
    reaper.join().unwrap();
    assert_eq!(
        asked,
        Ok(true),
        "has_thread waited on the reaper's store reads"
    );
}
