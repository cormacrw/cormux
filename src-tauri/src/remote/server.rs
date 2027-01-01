//! What a paired phone can ask of the core, and the stream it is sent. Every route calls the
//! function the webview's command calls, so the phone and the window can't disagree on a rule.
//!
//! The list is deliberately short: read the snapshot and a thread, talk to a thread, answer what
//! it asks, start a thread, delete one, list the skills its `/` picker offers, and load the
//! media it shared. Settings, repos and git
//! stay on the Mac.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{broadcast, mpsc};

use super::Pushed;
use crate::approvals::Answer;
use crate::attachments::PromptAttachment;
use crate::engines::{EngineKind, EngineStatus, ThreadModels};
use crate::error::Error;
use crate::feedback::{Change, NotificationPayload, ToastRaisedPayload};
use crate::media::MediaKind;
use crate::state::AppState;
use crate::teardown::{TeardownInput, TeardownPreview};
use crate::transcript::{StreamedEvent, ThreadConversations, TranscriptPage};
use crate::turn::SentMessage;
use crate::workspace_start::CreateWorkspaceInput;

/// A prompt can carry photos, as base64.
const MAX_BODY: usize = 48 * 1024 * 1024;

/// Threads one connection can follow at once: a phone shows one, and preloads a few.
const MAX_SUBSCRIPTIONS: usize = 32;

/// Keeps the connection's path through the network alive, and finds out when the phone is gone.
const PING_EVERY: Duration = Duration::from_secs(25);

/// Messages waiting to go out on one connection. A phone that can't keep up falls behind on its
/// thread streams, which tell it so, and never holds the core up.
const OUTBOX: usize = 256;

/// The device a request came from, once its token is checked.
#[derive(Clone)]
struct DeviceId(String);

struct ApiError(StatusCode, serde_json::Value);

impl ApiError {
    fn unauthorised() -> Self {
        Self(
            StatusCode::UNAUTHORIZED,
            json!({ "kind": "Unauthorized", "message": "This device isn't paired with Cormux." }),
        )
    }

    fn not_found() -> Self {
        Self(
            StatusCode::NOT_FOUND,
            json!({ "kind": "NotFound", "message": "Not found." }),
        )
    }
}

/// The body is the error as the webview gets it: `{ kind, message }`.
impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        let status = match error {
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let body = serde_json::to_value(&error)
            .unwrap_or_else(|_| json!({ "kind": "Io", "message": error.to_string() }));
        Self(status, body)
    }
}

impl From<tokio::task::JoinError> for ApiError {
    fn from(error: tokio::task::JoinError) -> Self {
        Error::from(error).into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

type Api<T> = std::result::Result<Json<T>, ApiError>;

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

/// `?token=`, for a client that can't set a header on a WebSocket or an image request.
fn query_token(query: Option<&str>) -> Option<&str> {
    query?
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
}

async fn authorised(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let token = bearer(request.headers()).or_else(|| query_token(request.uri().query()));
    let device = token.and_then(|token| {
        state
            .remote
            .devices()
            .authenticate(token, crate::time::unix_ms())
    });
    match device {
        Some(id) => {
            request.extensions_mut().insert(DeviceId(id));
            next.run(request).await
        }
        None => ApiError::unauthorised().into_response(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    app: &'static str,
    version: &'static str,
    name: String,
}

/// Open to anything that can reach the port: it is how a phone tells "the Mac is asleep" from
/// "I'm not paired any more".
async fn health() -> Json<Health> {
    Json(Health {
        app: "cormux",
        version: env!("CARGO_PKG_VERSION"),
        name: super::host_name(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest {
    code: String,
    #[serde(default)]
    device_name: String,
}

async fn pair(
    State(state): State<AppState>,
    Json(request): Json<PairRequest>,
) -> Api<super::Paired> {
    let paired = state
        .remote
        .pair(&request.code, &request.device_name, crate::time::unix_ms())?;
    // Settings lists the new device.
    state.out.changed();
    Ok(Json(paired))
}

async fn snapshot(State(state): State<AppState>) -> Api<crate::snapshot::Snapshot> {
    Ok(Json(crate::snapshot::build(&state).await?))
}

async fn engines(State(state): State<AppState>) -> Api<Vec<EngineStatus>> {
    let env = state.shell_env.current().await;
    Ok(Json(crate::engines::detect_engines(&env).await?))
}

#[derive(Deserialize)]
struct EngineQuery {
    engine: Option<EngineKind>,
}

/// The models a new thread on `engine` can start on; without one, the default engine's.
async fn engine_models(
    State(state): State<AppState>,
    Query(query): Query<EngineQuery>,
) -> Api<ThreadModels> {
    let engine = crate::settings::Settings::engine_or_default(&state.store, query.engine);
    Ok(Json(state.engines.engine_models(engine).await))
}

/// Skills the `/` picker offers a new thread off this repo, on `engine` or the default one.
async fn repo_skills(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
    Query(query): Query<EngineQuery>,
) -> Api<Vec<crate::skills::Skill>> {
    Ok(Json(
        crate::skills::for_new_thread(&state, &repo_id, query.engine).await?,
    ))
}

/// Skills the `/` picker offers for this thread's agent.
async fn thread_skills(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Api<Vec<crate::skills::Skill>> {
    Ok(Json(crate::skills::for_thread(&state, &thread_id).await?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    workspace_id: String,
    thread_id: String,
}

async fn create_thread(
    State(state): State<AppState>,
    Json(input): Json<CreateWorkspaceInput>,
) -> Api<Created> {
    let started = crate::workspace_start::create(&state, input).await?;
    Ok(Json(Created {
        workspace_id: started.workspace_id,
        thread_id: started.thread_id,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    after_seq: Option<i64>,
    before_seq: Option<i64>,
    limit: Option<u32>,
}

/// A window of the thread's transcript: its newest rows, those after `afterSeq` to catch up, or
/// those before `beforeSeq` to scroll back.
async fn thread_events(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Query(window): Query<Window>,
) -> Api<TranscriptPage> {
    let transcript = state.transcript.clone();
    let page = tokio::task::spawn_blocking(move || {
        transcript.window(
            &thread_id,
            window.after_seq,
            window.before_seq,
            window.limit,
        )
    })
    .await??;
    Ok(Json(page))
}

async fn thread_conversations(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Api<ThreadConversations> {
    let transcript = state.transcript.clone();
    let conversations =
        tokio::task::spawn_blocking(move || transcript.conversations(&thread_id)).await??;
    Ok(Json(conversations))
}

#[derive(Deserialize)]
struct PromptRequest {
    text: String,
    #[serde(default)]
    attachments: Vec<PromptAttachment>,
}

/// A phone has no files on the Mac, so what it attaches comes as data. A path would let it name
/// any file there for the agent to read.
fn without_paths(attachments: Vec<PromptAttachment>) -> Result<Vec<PromptAttachment>, Error> {
    if attachments
        .iter()
        .any(|attachment| attachment.path.is_some())
    {
        return Err(Error::Invalid(
            "Attachments from a phone are sent as data, not as a path.".into(),
        ));
    }
    Ok(attachments)
}

async fn send_prompt(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(request): Json<PromptRequest>,
) -> Api<Option<SentMessage>> {
    let attachments = without_paths(request.attachments)?;
    let sent = crate::turn::submit(&state, &thread_id, request.text, attachments).await?;
    Ok(Json(sent))
}

async fn stop_turn(State(state): State<AppState>, Path(thread_id): Path<String>) -> Api<()> {
    crate::turn::stop(&state, &thread_id).await?;
    Ok(Json(()))
}

/// The model the thread is on, with the ones it could be on.
async fn thread_models(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Api<ThreadModels> {
    crate::turn::thread_row(&state, &thread_id)?;
    Ok(Json(state.engines.thread_models(&thread_id).await?))
}

/// What deleting the thread would lose, for the phone to say before it asks.
async fn teardown_preview(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Api<TeardownPreview> {
    let thread = crate::turn::thread_row(&state, &thread_id)?;
    Ok(Json(
        crate::teardown::preview(&state, &thread.workspace_id).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TeardownRequest {
    delete_branch: bool,
}

/// Deletes the thread as the window's teardown does: its workspace and worktree go with it.
async fn teardown(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(request): Json<TeardownRequest>,
) -> Api<()> {
    let thread = crate::turn::thread_row(&state, &thread_id)?;
    let input = TeardownInput {
        workspace_id: thread.workspace_id,
        delete_branch: request.delete_branch,
    };
    crate::teardown::execute(&state, &input).await?;
    Ok(Json(()))
}

#[derive(Deserialize)]
struct DeleteWhenMergedRequest {
    on: bool,
}

/// Ticks or unticks Delete once merged, as the window's ⋯ menu does.
async fn delete_when_merged(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(request): Json<DeleteWhenMergedRequest>,
) -> Api<()> {
    crate::merge_cleanup::choose(&state, &thread_id, request.on)?;
    Ok(Json(()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalAnswer {
    approved: bool,
    deny_reason: Option<String>,
}

async fn resolve_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(answer): Json<ApprovalAnswer>,
) -> Api<()> {
    let answer = Answer::decision(answer.approved, answer.deny_reason);
    crate::approvals::commands::answer_and_notify(&state, &id, answer)?;
    Ok(Json(()))
}

#[derive(Deserialize)]
struct QuestionAnswer {
    answers: BTreeMap<String, String>,
}

async fn answer_question(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(answer): Json<QuestionAnswer>,
) -> Api<()> {
    crate::approvals::commands::answer_and_notify(&state, &id, Answer::Answers(answer.answers))?;
    Ok(Json(()))
}

#[derive(Deserialize)]
struct MediaRequest {
    /// The reference as the agent wrote it in its reply.
    source: String,
    /// The thread's worktree, which a relative reference is read against.
    workdir: Option<String>,
    /// When the reply was written, so it shows the version of the file it showed then.
    #[serde(default, rename = "asOfMs")]
    as_of_ms: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteMedia {
    kind: MediaKind,
    name: String,
    /// Where to load it from, on this server.
    url: String,
    /// Always `None` now, kept for phones built when small images came inline: the phone loads
    /// `url`, the same bytes without the base64.
    preview_url: Option<String>,
}

/// Copies media an agent referenced into the media folder and says where to load it; `null`
/// when the reference isn't a showable image or recording.
async fn resolve_media(
    State(state): State<AppState>,
    Json(request): Json<MediaRequest>,
) -> Api<Option<RemoteMedia>> {
    let media_dir = state.data_dir.media();
    let store = state.store.clone();
    let resolved = tokio::task::spawn_blocking(move || {
        crate::thread_media::resolve_at(
            &store,
            &media_dir,
            &request.source,
            request.workdir.as_deref().map(std::path::Path::new),
            request.as_of_ms,
        )
    })
    .await??;
    Ok(Json(resolved.and_then(|media| {
        let file = std::path::Path::new(&media.path).file_name()?.to_str()?;
        Some(RemoteMedia {
            url: format!("/v1/media/{file}"),
            kind: media.kind,
            name: media.name,
            preview_url: media.preview_url,
        })
    })))
}

/// The bytes a `Range` header asks for, first and last inclusive, of a file `len` long. `Err`
/// when it asks for none of the file.
fn byte_range(header: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|value| value.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several ranges at once is something no player asks for; the whole file answers it.
    if spec.contains(',') {
        return Ok(None);
    }
    let (first, last) = spec.split_once('-').ok_or(())?;
    let (first, last) = (first.trim(), last.trim());
    let range = if first.is_empty() {
        let suffix: u64 = last.parse().map_err(|_| ())?;
        (len.saturating_sub(suffix), len.saturating_sub(1))
    } else {
        let first: u64 = first.parse().map_err(|_| ())?;
        let last = if last.is_empty() {
            len.saturating_sub(1)
        } else {
            last.parse::<u64>()
                .map_err(|_| ())?
                .min(len.saturating_sub(1))
        };
        (first, last)
    };
    if len == 0 || range.0 > range.1 || range.0 >= len {
        return Err(());
    }
    Ok(Some(range))
}

/// One file from the media folder, the only folder served. Ranges are honoured, which a video
/// player needs to seek.
async fn media(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    // A single file name: nothing that could step out of the folder.
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return ApiError::not_found().into_response();
    }
    let path = state.data_dir.media().join(&name);
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        return ApiError::not_found().into_response();
    };
    let Ok(metadata) = file.metadata().await else {
        return ApiError::not_found().into_response();
    };
    if !metadata.is_file() {
        return ApiError::not_found().into_response();
    }
    let len = metadata.len();
    let mime = crate::media::format_of(&name)
        .map(|format| format.mime)
        .unwrap_or("application/octet-stream");
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let range = match byte_range(range, len) {
        Ok(range) => range,
        Err(()) => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{len}"))],
            )
                .into_response();
        }
    };
    let (first, last) = range.unwrap_or((0, len.saturating_sub(1)));
    let count = if len == 0 { 0 } else { last - first + 1 };
    if first > 0 && file.seek(std::io::SeekFrom::Start(first)).await.is_err() {
        return ApiError::not_found().into_response();
    }
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file.take(count)));
    let mut response = Response::new(body);
    *response.status_mut() = if range.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    // A name in the media folder is never given other bytes: a copy's is keyed on its source's
    // path, size, and modified and changed times, and only lands if the source was still that
    // version once copied (`thread_media::copy_version`); a thumbnail's is keyed on what it
    // shows. Every file lands whole by rename (`media::put_whole`), and names starting with a
    // dot, as the part-written ones do, are never served.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    if range.is_some()
        && let Ok(value) = HeaderValue::from_str(&format!("bytes {first}-{last}/{len}"))
    {
        headers.insert(header::CONTENT_RANGE, value);
    }
    response
}

/// What the phone sends on its connection.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum ClientMessage {
    /// Start sending this thread's events as they happen.
    Subscribe {
        thread_id: String,
    },
    Unsubscribe {
        thread_id: String,
    },
}

/// What the phone is sent.
#[derive(Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum ServerMessage {
    /// First, once: the snapshot version as the connection opened.
    Hello {
        version: u64,
    },
    /// Something the snapshot shows changed. Versions are consecutive; a gap means refetch,
    /// which every one of these means anyway.
    StateChanged {
        version: u64,
        change: Change,
    },
    /// The phone fell behind and missed changes: refetch the snapshot.
    Resync,
    Toast {
        payload: ToastRaisedPayload,
    },
    Notification {
        payload: NotificationPayload,
    },
    ThreadEvent {
        thread_id: String,
        event: Box<StreamedEvent>,
    },
    /// A message the server couldn't act on.
    Error {
        message: String,
    },
}

impl From<Pushed> for ServerMessage {
    fn from(pushed: Pushed) -> Self {
        match pushed {
            Pushed::StateChanged { version, change } => Self::StateChanged { version, change },
            Pushed::Toast(payload) => Self::Toast { payload },
            Pushed::Notification(payload) => Self::Notification { payload },
        }
    }
}

/// A thread being followed; dropping it stops the following.
struct Following(tokio::task::JoinHandle<()>);

impl Drop for Following {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn follow(state: &AppState, thread_id: String, outbox: mpsc::Sender<ServerMessage>) -> Following {
    let transcript = state.transcript.clone();
    let mut stream = transcript.subscribe(&thread_id);
    Following(tokio::spawn(async move {
        while let Some(event) = transcript.next(&thread_id, &mut stream).await {
            let message = ServerMessage::ThreadEvent {
                thread_id: thread_id.clone(),
                event: Box::new(event),
            };
            if outbox.send(message).await.is_err() {
                return;
            }
        }
    }))
}

async fn send(socket: &mut WebSocket, message: &ServerMessage) -> bool {
    let Ok(text) = serde_json::to_string(message) else {
        return true;
    };
    socket.send(Message::Text(text.into())).await.is_ok()
}

async fn connect(
    State(state): State<AppState>,
    Extension(device): Extension<DeviceId>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| session(state, device.0, socket))
}

async fn session(state: AppState, device_id: String, mut socket: WebSocket) {
    // Subscribed before the hello, so no change after its version is missed.
    let mut feed = state.remote.feed();
    let mut epoch = state.remote.epoch();
    let (outbox, mut outgoing) = mpsc::channel::<ServerMessage>(OUTBOX);
    let mut following: HashMap<String, Following> = HashMap::new();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let hello = ServerMessage::Hello {
        version: state.out.version(),
    };
    if !send(&mut socket, &hello).await {
        return;
    }
    loop {
        let alive = tokio::select! {
            received = socket.recv() => match received {
                Some(Ok(Message::Text(text))) => {
                    match serde_json::from_str::<ClientMessage>(&text) {
                        Ok(ClientMessage::Subscribe { thread_id }) => {
                            if following.contains_key(&thread_id) {
                                true
                            } else if following.len() >= MAX_SUBSCRIPTIONS {
                                let message = ServerMessage::Error {
                                    message: "Too many threads followed at once.".into(),
                                };
                                send(&mut socket, &message).await
                            } else {
                                let follower = follow(&state, thread_id.clone(), outbox.clone());
                                following.insert(thread_id, follower);
                                true
                            }
                        }
                        Ok(ClientMessage::Unsubscribe { thread_id }) => {
                            following.remove(&thread_id);
                            true
                        }
                        Err(error) => {
                            let message = ServerMessage::Error {
                                message: format!("Not a message Cormux knows: {error}"),
                            };
                            send(&mut socket, &message).await
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => false,
                // Pings are answered for us; pongs and binary frames need nothing.
                Some(Ok(_)) => true,
            },
            pushed = feed.recv() => match pushed {
                Ok(pushed) => send(&mut socket, &pushed.into()).await,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    send(&mut socket, &ServerMessage::Resync).await
                }
                Err(broadcast::error::RecvError::Closed) => false,
            },
            Some(message) = outgoing.recv() => send(&mut socket, &message).await,
            changed = epoch.changed() => {
                changed.is_ok() && state.remote.welcomes(&device_id)
            }
            _ = ping.tick() => socket.send(Message::Ping(Vec::new().into())).await.is_ok(),
        };
        if !alive {
            break;
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

pub fn router(state: AppState) -> Router {
    let open = Router::new()
        .route("/v1/health", get(health))
        .route("/v1/pair", post(pair));
    let paired = Router::new()
        .route("/v1/snapshot", get(snapshot))
        .route("/v1/engines", get(engines))
        .route("/v1/engines/models", get(engine_models))
        .route("/v1/repos/{repo_id}/skills", get(repo_skills))
        .route("/v1/threads", post(create_thread))
        .route("/v1/threads/{thread_id}/skills", get(thread_skills))
        .route("/v1/threads/{thread_id}/events", get(thread_events))
        .route(
            "/v1/threads/{thread_id}/conversations",
            get(thread_conversations),
        )
        .route("/v1/threads/{thread_id}/models", get(thread_models))
        .route("/v1/threads/{thread_id}/prompt", post(send_prompt))
        .route("/v1/threads/{thread_id}/stop", post(stop_turn))
        .route(
            "/v1/threads/{thread_id}/teardown",
            get(teardown_preview).post(teardown),
        )
        .route(
            "/v1/threads/{thread_id}/delete-when-merged",
            post(delete_when_merged),
        )
        .route("/v1/approvals/{id}", post(resolve_approval))
        .route("/v1/questions/{id}", post(answer_question))
        .route("/v1/media/resolve", post(resolve_media))
        .route("/v1/media/{name}", get(media))
        .route("/v1/ws", get(connect))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            authorised,
        ));
    open.merge(paired)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_header_names_the_bytes_to_send() {
        assert_eq!(byte_range(None, 10), Ok(None));
        assert_eq!(byte_range(Some("bytes=0-"), 10), Ok(Some((0, 9))));
        assert_eq!(byte_range(Some("bytes=2-5"), 10), Ok(Some((2, 5))));
        assert_eq!(byte_range(Some("bytes=5-99"), 10), Ok(Some((5, 9))));
        assert_eq!(byte_range(Some("bytes=-4"), 10), Ok(Some((6, 9))));
        assert_eq!(byte_range(Some("bytes=-40"), 10), Ok(Some((0, 9))));
        assert_eq!(byte_range(Some("bytes=10-"), 10), Err(()));
        assert_eq!(byte_range(Some("bytes=5-2"), 10), Err(()));
        assert_eq!(byte_range(Some("bytes=x-"), 10), Err(()));
        assert_eq!(byte_range(Some("bytes=0-"), 0), Err(()));
        assert_eq!(byte_range(Some("bytes=0-1,4-5"), 10), Ok(None));
    }

    #[test]
    fn the_token_is_read_from_the_header_or_the_query() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer abc"),
        );
        assert_eq!(bearer(&headers), Some("abc"));
        assert_eq!(bearer(&HeaderMap::new()), None);
        assert_eq!(query_token(Some("limit=5&token=abc")), Some("abc"));
        assert_eq!(query_token(Some("limit=5")), None);
        assert_eq!(query_token(None), None);
    }
}
