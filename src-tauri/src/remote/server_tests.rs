//! The runner as a phone meets it: a real listener on loopback, asked over HTTP and a WebSocket.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::engines::{AgentEvent, EngineCommand, MessageRole};
use crate::feedback::RecordingOutput;
use crate::model::{ThreadRole, ThreadStatus, WorkspaceLifecycle};
use crate::store::fixtures;
use crate::store::types::{ThreadRow, WorkspaceRow};
use crate::thread_runtime::fake::FakeEngines;

const W: &str = "w1";
const T: &str = "t1";

struct Runner {
    state: AppState,
    fake: FakeEngines,
    _recording: Arc<RecordingOutput>,
    _dir: tempfile::TempDir,
    _bound: Bound,
    base: String,
    token: String,
    device_id: String,
    http: reqwest::Client,
}

impl Runner {
    /// A runner with one thread and one paired phone.
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, recording, fake) =
            AppState::faked(crate::paths::DataDir::new(dir.path().to_path_buf()));
        state.store.upsert_repo(&fixtures::repo("r1")).unwrap();
        state
            .store
            .insert_workspace(&WorkspaceRow {
                worktree_path: dir.path().display().to_string(),
                ..fixtures::workspace(W, WorkspaceLifecycle::Idle)
            })
            .unwrap();
        state
            .store
            .upsert_thread(
                &ThreadRow::new(T, W, ThreadRole::Lead, "claude").with_status(ThreadStatus::Idle),
            )
            .unwrap();
        state.remote.set_listening(true, Listening::default());
        let phone = state.remote.devices().pair("Phone", 0).unwrap();
        let bound = bind(
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            &server::router(state.clone()),
        )
        .await
        .unwrap();
        Self {
            base: format!("127.0.0.1:{}", bound.port),
            state,
            fake,
            _recording: recording,
            _dir: dir,
            _bound: bound,
            token: phone.token,
            device_id: phone.device_id,
            http: reqwest::Client::new(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.base)
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.http
            .get(self.url(path))
            .bearer_auth(&self.token)
            .send()
            .await
            .unwrap()
    }

    async fn post(&self, path: &str, body: Value) -> reqwest::Response {
        self.http
            .post(self.url(path))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .unwrap()
    }

    async fn socket(&self) -> Socket {
        let url = format!("ws://{}/v1/ws?token={}", self.base, self.token);
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        Socket(socket)
    }
}

struct Socket(
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
);

impl Socket {
    /// The next message the server sent, or `None` once it closed the connection.
    async fn next(&mut self) -> Option<Value> {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.0.next())
                .await
                .expect("the server sent nothing");
            match frame {
                Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
                Some(Ok(_)) => {}
            }
        }
    }

    async fn say(&mut self, message: Value) {
        self.0
            .send(Message::Text(message.to_string().into()))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn nothing_but_health_and_pairing_answers_without_a_paired_token() {
    let runner = Runner::start().await;
    let anonymous = reqwest::Client::new();

    let health = anonymous
        .get(runner.url("/v1/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), 200);
    assert_eq!(health.json::<Value>().await.unwrap()["app"], "cormux");

    for path in ["/v1/snapshot", "/v1/ws", "/v1/media/x.png", "/v1/engines"] {
        let refused = anonymous.get(runner.url(path)).send().await.unwrap();
        assert_eq!(refused.status(), 401, "{path}");
    }
    let wrong = anonymous
        .get(runner.url("/v1/snapshot"))
        .bearer_auth(devices::secret())
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 401);
    let prompt = anonymous
        .post(runner.url(&format!("/v1/threads/{T}/prompt")))
        .json(&json!({ "text": "rm -rf" }))
        .send()
        .await
        .unwrap();
    assert_eq!(prompt.status(), 401);
}

#[tokio::test]
async fn a_phone_pairs_with_the_code_shown_and_then_reads_the_snapshot() {
    let runner = Runner::start().await;
    let settings = Settings {
        remote_enabled: true,
        ..Settings::default()
    };
    runner.state.remote.set_listening(
        true,
        Listening {
            address: Some(Ipv4Addr::new(100, 65, 0, 2)),
            error: None,
        },
    );
    let shown = runner
        .state
        .remote
        .begin_pairing(&settings, crate::time::unix_ms())
        .unwrap();
    let code = shown.uri.split("code=").nth(1).unwrap();
    let code = code.split('&').next().unwrap();
    let anonymous = reqwest::Client::new();

    let wrong = anonymous
        .post(runner.url("/v1/pair"))
        .json(&json!({ "code": "nope", "deviceName": "Phone" }))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 400);
    let paired: Value = anonymous
        .post(runner.url("/v1/pair"))
        .json(&json!({ "code": code, "deviceName": "Second phone" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let snapshot: Value = anonymous
        .get(runner.url("/v1/snapshot"))
        .bearer_auth(paired["token"].as_str().unwrap())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snapshot["persisted"]["threads"][0]["id"], T);
    let names: Vec<&str> = snapshot["remote"]["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|device| device["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Phone", "Second phone"]);
    // A token is handed over once, and never read back.
    assert!(!snapshot.to_string().contains(&runner.token));
}

#[tokio::test]
async fn a_prompt_from_a_phone_reaches_the_threads_agent() {
    let runner = Runner::start().await;
    let mut engine = runner.fake.engine(T);

    let sent = runner
        .post(
            &format!("/v1/threads/{T}/prompt"),
            json!({ "text": "Run the tests" }),
        )
        .await;
    assert_eq!(sent.status(), 200);
    assert_eq!(sent.json::<Value>().await.unwrap()["text"], "Run the tests");

    let prompt = loop {
        match tokio::time::timeout(Duration::from_secs(5), engine.recv()).await {
            Ok(Some(EngineCommand::Prompt(prompt))) => break prompt.text,
            Ok(Some(_)) => {}
            other => panic!("no prompt: {other:?}"),
        }
    };
    assert_eq!(
        crate::workspace_start::without_branch_note(&prompt),
        "Run the tests"
    );
}

#[tokio::test]
async fn a_phone_reads_the_model_a_thread_is_on() {
    let runner = Runner::start().await;
    let models = runner.get(&format!("/v1/threads/{T}/models")).await;
    assert_eq!(models.status(), 200);
    let models = models.json::<Value>().await.unwrap();
    assert!(models["options"].is_array());
    assert_eq!(runner.get("/v1/threads/nope/models").await.status(), 400);
}

#[tokio::test]
async fn a_phone_deletes_a_thread_after_reading_what_that_loses() {
    let runner = Runner::start().await;

    let preview = runner.get(&format!("/v1/threads/{T}/teardown")).await;
    assert_eq!(preview.status(), 200);
    let preview = preview.json::<Value>().await.unwrap();
    assert_eq!(preview["workspaceId"], W);
    assert!(preview["dataLoss"]["askFirst"].is_boolean());

    let deleted = runner
        .post(
            &format!("/v1/threads/{T}/teardown"),
            json!({ "deleteBranch": false }),
        )
        .await;
    assert_eq!(deleted.status(), 200);
    let snapshot = runner.get("/v1/snapshot").await.json::<Value>().await;
    let live = snapshot.unwrap()["workspaces"].as_array().unwrap().clone();
    assert!(live.iter().all(|workspace| workspace["id"] != W));

    let unknown = runner
        .post(
            "/v1/threads/nope/teardown",
            json!({ "deleteBranch": false }),
        )
        .await;
    assert_eq!(unknown.status(), 400);
}

/// A path names a file on the Mac for the agent to open, which a phone has no business doing.
#[tokio::test]
async fn an_attachment_from_a_phone_cant_name_a_file_on_the_mac() {
    let runner = Runner::start().await;
    let refused = runner
        .post(
            &format!("/v1/threads/{T}/prompt"),
            json!({
                "text": "Look",
                "attachments": [{ "name": "id_rsa", "path": "/Users/me/.ssh/id_rsa" }],
            }),
        )
        .await;
    assert_eq!(refused.status(), 400);
    assert_eq!(refused.json::<Value>().await.unwrap()["kind"], "Invalid");
}

#[tokio::test]
async fn an_answer_nothing_waits_on_comes_back_as_the_cores_error() {
    let runner = Runner::start().await;
    runner
        .state
        .store
        .insert_pending_approval(
            "a1",
            T,
            "Bash",
            &crate::model::ApprovalPayload::titled("Use Bash"),
        )
        .unwrap();

    let refused = runner
        .post("/v1/approvals/a1", json!({ "approved": true }))
        .await;
    assert!(refused.status().is_server_error() || refused.status().is_client_error());
    let body: Value = refused.json().await.unwrap();
    assert!(
        body["kind"].is_string() && body["message"].is_string(),
        "{body}"
    );
}

#[tokio::test]
async fn only_files_in_the_media_folder_are_served_and_a_range_gets_its_bytes() {
    let runner = Runner::start().await;
    let media = runner.state.data_dir.media();
    std::fs::create_dir_all(&media).unwrap();
    std::fs::write(media.join("clip.mp4"), b"0123456789").unwrap();
    std::fs::write(media.parent().unwrap().join("secret.png"), b"secret").unwrap();

    let whole = runner.get("/v1/media/clip.mp4").await;
    assert_eq!(whole.status(), 200);
    assert_eq!(whole.headers()["content-type"], "video/mp4");
    assert_eq!(whole.headers()["accept-ranges"], "bytes");
    assert_eq!(
        whole.headers()["cache-control"],
        "private, max-age=31536000, immutable"
    );
    assert_eq!(whole.bytes().await.unwrap().as_ref(), b"0123456789");

    let part = self::ranged(&runner, "bytes=2-5").await;
    assert_eq!(part.status(), 206);
    assert_eq!(part.headers()["content-range"], "bytes 2-5/10");
    assert_eq!(part.bytes().await.unwrap().as_ref(), b"2345");
    let tail = self::ranged(&runner, "bytes=-3").await;
    assert_eq!(tail.bytes().await.unwrap().as_ref(), b"789");
    assert_eq!(self::ranged(&runner, "bytes=20-").await.status(), 416);

    for outside in ["/v1/media/..%2Fsecret.png", "/v1/media/%2E%2E%2Fsecret.png"] {
        assert_eq!(runner.get(outside).await.status(), 404, "{outside}");
    }
    assert_eq!(runner.get("/v1/media/missing.png").await.status(), 404);
}

async fn ranged(runner: &Runner, range: &str) -> reqwest::Response {
    runner
        .http
        .get(runner.url("/v1/media/clip.mp4"))
        .bearer_auth(&runner.token)
        .header("range", range)
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn a_shared_screenshot_resolves_to_somewhere_the_phone_can_load_it() {
    let runner = Runner::start().await;
    const PNG: &[u8] = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
    let workdir = runner._dir.path().join("work");
    std::fs::create_dir_all(&workdir).unwrap();
    std::fs::write(workdir.join("after.png"), PNG).unwrap();

    let resolved: Value = runner
        .post(
            "/v1/media/resolve",
            json!({ "source": "after.png", "workdir": workdir }),
        )
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(resolved["name"], "after.png");
    // It was sent inline as a data URL too, a third bigger than the file the phone loads anyway.
    assert!(resolved["previewUrl"].is_null(), "{resolved}");
    let loaded = runner.get(resolved["url"].as_str().unwrap()).await;
    assert_eq!(loaded.status(), 200);
    assert_eq!(loaded.bytes().await.unwrap().as_ref(), PNG);

    let nothing: Value = runner
        .post("/v1/media/resolve", json!({ "source": "missing.png" }))
        .await
        .json()
        .await
        .unwrap();
    assert!(nothing.is_null());
}

#[tokio::test]
async fn a_connected_phone_hears_changes_and_the_threads_it_follows() {
    let runner = Runner::start().await;
    let mut socket = runner.socket().await;
    let hello = socket.next().await.unwrap();
    assert_eq!(hello["type"], "hello");
    let version = hello["version"].as_u64().unwrap();

    runner.state.out.changed();
    let changed = socket.next().await.unwrap();
    assert_eq!(changed["type"], "stateChanged");
    assert_eq!(changed["version"], version + 1);

    let said = |thread: &str, text: &str| {
        runner
            .state
            .transcript
            .append(
                thread,
                AgentEvent::MessageChunk {
                    role: MessageRole::Agent,
                    text: text.into(),
                },
            )
            .unwrap();
    };
    // Not followed yet, so not sent.
    said(T, "before");
    socket
        .say(json!({ "type": "subscribe", "threadId": T }))
        .await;
    // The server has the subscription once it answers something sent after it.
    socket.say(json!({ "type": "nonsense" })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");

    said(T, "after");
    let event = socket.next().await.unwrap();
    assert_eq!(event["type"], "threadEvent");
    assert_eq!(event["threadId"], T);
    assert!(event["event"].to_string().contains("after"), "{event}");

    socket
        .say(json!({ "type": "unsubscribe", "threadId": T }))
        .await;
    socket.say(json!({ "type": "nonsense" })).await;
    assert_eq!(socket.next().await.unwrap()["type"], "error");
    said(T, "unheard");
    runner.state.out.toast(Default::default());
    assert_eq!(socket.next().await.unwrap()["type"], "toast");
}

#[tokio::test]
async fn revoking_a_phone_closes_its_connection_and_refuses_its_token() {
    let runner = Runner::start().await;
    let mut socket = runner.socket().await;
    assert_eq!(socket.next().await.unwrap()["type"], "hello");

    runner.state.remote.revoke(&runner.device_id).unwrap();

    assert!(socket.next().await.is_none(), "still connected");
    assert_eq!(runner.get("/v1/snapshot").await.status(), 401);
}

#[tokio::test]
async fn turning_the_runner_off_closes_connected_phones() {
    let runner = Runner::start().await;
    let mut socket = runner.socket().await;
    assert_eq!(socket.next().await.unwrap()["type"], "hello");

    runner
        .state
        .remote
        .set_listening(false, Listening::default());

    assert!(socket.next().await.is_none(), "still connected");
}

#[tokio::test]
async fn a_port_something_else_has_is_reported_and_taken_once_it_is_free() {
    let (state, _recording, _fake) =
        AppState::faked(crate::paths::DataDir::new(std::env::temp_dir()));
    let router = server::router(state);
    let other = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = other.local_addr().unwrap();
    let mut slot = None;

    let error = reconcile(&mut slot, Some(address), &router).await.unwrap();
    assert!(error.contains("already in use"), "{error}");
    assert!(slot.is_none());

    drop(other);
    assert_eq!(reconcile(&mut slot, Some(address), &router).await, None);
    assert!(slot.is_some());
    // Already serving it: left alone.
    let serving = slot.as_ref().map(|bound| bound.serving.id());
    assert_eq!(reconcile(&mut slot, Some(address), &router).await, None);
    assert_eq!(slot.as_ref().map(|bound| bound.serving.id()), serving);

    assert_eq!(reconcile(&mut slot, None, &router).await, None);
    assert!(slot.is_none());
}
