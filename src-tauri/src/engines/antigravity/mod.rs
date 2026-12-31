//! The Antigravity adapter: one `agy acp` per thread, spoken to over the Agent Client Protocol
//! (JSON-RPC on stdin and stdout).
//!
//! Findings against Antigravity CLI 1.5 (ACP server 1.6):
//! - `initialize`, then `session/new` with the worktree as `cwd`, or `session/resume` with a
//!   saved session's id in a new process. Resuming doesn't replay the conversation.
//! - What the session is told goes in `session/new`'s `_meta.antigravity.systemPrompt.append`.
//! - A turn is one `session/prompt` request, answered when the turn ends with a `stopReason`.
//!   What happens meanwhile arrives as `session/update` notifications.
//! - A prompt sent mid-turn joins that turn: the earlier request is answered `end_turn` at
//!   once and the later one when the turn is over. So a turn has ended when every prompt sent
//!   has its answer.
//! - `session/cancel` is a notification; the prompt is then answered `cancelled`. Permission
//!   requests still open have to be answered `cancelled` too.
//! - Edits, commands and MCP tools ask first, as `session/request_permission` requests with
//!   `allow_once` and `reject_once` options. Reads don't ask.
//! - MCP servers are given per session, and only by URL (`mcpCapabilities.http`), so the
//!   host's tools are served on a loopback port (`mcp_http`). A call to one shows as the
//!   `call_mcp_tool` tool with the server and tool in its input.
//! - The model and its thinking level are two session config options (`model`,
//!   `thought_level`), set with `session/set_config_option`. `agy models` lists every pair as
//!   one id (`gemini-4-neon-high`); the pickers offer the two halves.

mod map;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{RwLock, mpsc, oneshot};
use tokio::time::timeout;

use super::child::{ChildSpec, STOPS_WITHIN};
use super::detect::resolve_binary;
use super::events::{AgentEvent, EngineKind, MessageRole};
use super::mcp_http::McpEndpoint;
use super::models::{ModelOption, options};
use super::prompt::Prompt;
use super::rpc::{Framing, Incoming, Rpc};
use super::{
    EngineCommand, EngineHandle, EngineOutput, Engines, HostToolsConfig, LaunchConfig, Launching,
    PermissionAnswer, PermissionRequest, TurnTokens,
};
use crate::error::{Error, Result};
use crate::model::StopReason;
use crate::shell_env::ShellEnv;

/// How long the ACP server gets to start and open the session.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(120);

const MODEL_OPTION: &str = "model";
const EFFORT_OPTION: &str = "thought_level";

/// Launches `agy acp` from the login shell's PATH, in its environment.
pub struct AntigravityEngines {
    env: Arc<RwLock<ShellEnv>>,
}

impl AntigravityEngines {
    pub fn new(env: Arc<RwLock<ShellEnv>>) -> Self {
        Self { env }
    }
}

impl Engines for AntigravityEngines {
    fn launch(
        &self,
        config: LaunchConfig,
        output: mpsc::UnboundedSender<EngineOutput>,
    ) -> Launching<'_> {
        Box::pin(async move {
            let env = self.env.read().await.clone();
            let name = EngineKind::Antigravity.binary();
            let spec = ChildSpec {
                name,
                label: config.thread_id.clone(),
                binary: resolve_binary(&env, name).unwrap_or_else(|| PathBuf::from(name)),
                args: vec!["acp".into()],
                cwd: config.cwd.clone(),
                env: (!env.vars().is_empty()).then(|| env.vars().clone()),
            };
            let mut rpc = Rpc::spawn(spec, Framing::JsonRpc)?;
            let opened = timeout(HANDSHAKE_TIMEOUT, open(&mut rpc, &config, &output)).await;
            let opened = match opened {
                Ok(Ok(opened)) => opened,
                Ok(Err(error)) => {
                    rpc.shutdown().await;
                    return Err(error);
                }
                Err(_) => {
                    rpc.shutdown().await;
                    return Err(Error::Engine(
                        "timed out waiting for Antigravity to start".into(),
                    ));
                }
            };
            let pgid = rpc.pid();
            let session = Session {
                rpc,
                output,
                session: opened.session,
                host: config.host_tools,
                _endpoint: opened.endpoint,
                initial: opened.initial,
                announced: false,
                prompts: HashSet::new(),
                failed: None,
                asked: HashMap::new(),
                waiting: HashMap::new(),
                speaking: None,
                usage: None,
                spent: None,
            };
            let (commands, received) = mpsc::unbounded_channel();
            tokio::spawn(session.run(received));
            Ok(EngineHandle {
                commands,
                pgid,
                stops_within: STOPS_WITHIN,
            })
        })
    }
}

struct Opened {
    session: String,
    /// Kept for as long as the session might call the host's tools.
    endpoint: Option<McpEndpoint>,
    /// The model and thinking level the session opened on, to go back to.
    initial: HashMap<&'static str, String>,
}

/// The handshake, and the session the thread is served by: a new one, or the one to resume.
async fn open(
    rpc: &mut Rpc,
    config: &LaunchConfig,
    host: &mpsc::UnboundedSender<EngineOutput>,
) -> Result<Opened> {
    rpc.call(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
            },
            "clientInfo": { "name": "cormux", "title": "Cormux", "version": env!("CARGO_PKG_VERSION") },
        }),
    )
    .await?;
    let mut brief = config.instructions.clone();
    let mut servers = Vec::new();
    let mut endpoint = None;
    if let Some(tools) = &config.host_tools {
        if !tools.instructions.is_empty() {
            brief.push_str("\n\n");
            brief.push_str(&tools.instructions);
        }
        let serving = McpEndpoint::serve(tools.server_name.clone(), host.clone()).await?;
        servers.push(json!({
            "type": "http", "name": tools.server_name, "url": serving.url, "headers": [],
        }));
        endpoint = Some(serving);
    }
    let mut params = json!({
        "cwd": config.cwd,
        "mcpServers": servers,
        "_meta": { "antigravity": { "systemPrompt": { "append": brief } } },
    });
    let method = match &config.resume {
        Some(session) => {
            params["sessionId"] = json!(session);
            "session/resume"
        }
        None => "session/new",
    };
    let opened = rpc.call(method, params).await.map_err(sign_in_hint)?;
    let session = opened
        .get("sessionId")
        .and_then(Value::as_str)
        .or(config.resume.as_deref())
        .ok_or_else(|| Error::Engine("Antigravity opened a session without an id".into()))?
        .to_string();
    let mut initial = HashMap::new();
    let offered = opened.get("configOptions").and_then(Value::as_array);
    for option in offered.into_iter().flatten() {
        let current = option.get("currentValue").and_then(Value::as_str);
        for id in [MODEL_OPTION, EFFORT_OPTION] {
            if let (Some(current), true) = (current, option.get("id") == Some(&json!(id))) {
                initial.insert(id, current.to_string());
            }
        }
    }
    for (option, value) in [
        (MODEL_OPTION, &config.model),
        (EFFORT_OPTION, &config.effort),
    ] {
        let Some(value) = value else {
            continue;
        };
        // A level the model doesn't offer is refused, and the session stays on its own.
        let params = json!({ "sessionId": session, "configId": option, "value": value });
        if let Err(error) = rpc.call("session/set_config_option", params).await {
            log::warn!("antigravity {option}: {error}");
        }
    }
    Ok(Opened {
        session,
        endpoint,
        initial,
    })
}

fn sign_in_hint(error: Error) -> Error {
    let said = error.to_string();
    if said.to_lowercase().contains("auth") {
        Error::Engine(format!(
            "{said}. Sign in to Antigravity by running `agy login` in a terminal."
        ))
    } else {
        error
    }
}

/// The models `agy models` lists, as the model picker offers them.
pub async fn list_models(env: &ShellEnv) -> Result<Vec<ModelOption>> {
    let name = EngineKind::Antigravity.binary();
    let binary = resolve_binary(env, name)
        .ok_or_else(|| Error::Engine("Antigravity isn't installed".into()))?;
    let mut command = tokio::process::Command::new(binary);
    env.apply(&mut command);
    command.arg("models").stdin(Stdio::null());
    let listed = timeout(Duration::from_secs(20), command.output())
        .await
        .map_err(|_| Error::Engine("timed out listing Antigravity's models".into()))?
        .map_err(|error| Error::Engine(error.to_string()))?;
    Ok(models_from(&String::from_utf8_lossy(&listed.stdout)))
}

/// The thinking levels a model can run at. A model that doesn't offer one refuses it.
pub fn efforts() -> Vec<ModelOption> {
    options(&[
        ("low", "Low"),
        ("medium", "Medium"),
        ("high", "High"),
        ("xhigh", "Extra high"),
    ])
}

/// `agy models` prints one `id<TAB>name` line per model and thinking level
/// (`gemini-4-neon-high`, `Gemini 4 Neon (High)`). The session's model option takes the model
/// alone, so each is listed once, without its level.
fn models_from(listed: &str) -> Vec<ModelOption> {
    let mut models: Vec<ModelOption> = Vec::new();
    for line in listed.lines() {
        let Some((id, label)) = line.split_once('\t') else {
            continue;
        };
        let (mut id, mut label) = (id.trim(), label.trim());
        let level = efforts()
            .into_iter()
            .find_map(|effort| id.strip_suffix(&format!("-{}", effort.id)).map(str::len));
        if let Some(model) = level {
            id = &id[..model];
            label = label.rsplit_once(" (").map_or(label, |(name, _)| name);
        }
        if !id.is_empty() && !models.iter().any(|model| model.id == id) {
            models.push(ModelOption {
                id: id.into(),
                label: label.into(),
            });
        }
    }
    models
}

/// One of the host's own requests, waiting for Antigravity's answer.
enum Asked {
    Prompt,
    Other(&'static str),
}

struct Session {
    rpc: Rpc,
    output: mpsc::UnboundedSender<EngineOutput>,
    session: String,
    host: Option<HostToolsConfig>,
    _endpoint: Option<McpEndpoint>,
    initial: HashMap<&'static str, String>,
    /// Whether the thread has been told its session id, which waits for the first turn.
    announced: bool,
    /// Prompts sent and not yet answered; the turn is over when there are none.
    prompts: HashSet<u64>,
    /// Why a prompt of this turn failed, kept for the turn's end.
    failed: Option<(StopReason, Option<String>)>,
    asked: HashMap<u64, Asked>,
    /// Permission requests waiting on the user, by the id their card carries: Antigravity's
    /// request id, and the options it offered.
    waiting: HashMap<String, (Value, Value)>,
    /// The message or thought the last chunk belonged to.
    speaking: Option<String>,
    usage: Option<(u64, u64)>,
    /// What this turn's prompts said they spent, when Antigravity says.
    spent: Option<TurnTokens>,
}

type Answered = mpsc::UnboundedSender<(String, PermissionAnswer)>;

impl Session {
    /// One session's loop: commands in, Antigravity's messages out as engine-neutral output.
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<EngineCommand>) {
        // Answers come back off the loop, which has to keep reading while the host decides.
        let (answered, mut answers) = mpsc::unbounded_channel();
        loop {
            let step = tokio::select! {
                command = commands.recv() => match command {
                    Some(EngineCommand::Shutdown) | None => break,
                    Some(command) => self.command(command).await,
                },
                message = self.rpc.next() => match message {
                    Ok(Some(message)) => self.message(message, &answered).await,
                    Ok(None) => {
                        let _ = self.output.send(EngineOutput::Exited);
                        break;
                    }
                    Err(error) => Err(error),
                },
                Some((id, answer)) = answers.recv() => self.answered(&id, &answer).await,
            };
            if let Err(error) = step {
                // Saved, so after a reload the thread still says why its turn ended.
                let _ = self.output.send(EngineOutput::TurnEnded {
                    stop_reason: StopReason::failed(None),
                    error: Some(error.to_string()),
                    next_queued: false,
                });
                break;
            }
        }
        self.rpc.shutdown().await;
    }

    async fn command(&mut self, command: EngineCommand) -> Result<()> {
        match command {
            EngineCommand::Prompt(prompt) => {
                let params = json!({ "sessionId": self.session, "prompt": content(&prompt) });
                let id = self.rpc.request("session/prompt", params).await?;
                self.asked.insert(id, Asked::Prompt);
                self.prompts.insert(id);
                if !self.announced {
                    self.announced = true;
                    self.say(AgentEvent::SessionStarted {
                        session_id: self.session.clone(),
                    });
                }
                Ok(())
            }
            EngineCommand::Cancel => {
                if self.prompts.is_empty() {
                    return Ok(());
                }
                let params = json!({ "sessionId": self.session });
                self.rpc.notify("session/cancel", Some(params)).await?;
                for (_, (request, _)) in std::mem::take(&mut self.waiting) {
                    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
                    self.rpc.respond(&request, cancelled).await?;
                }
                Ok(())
            }
            EngineCommand::SetModel(model) => self.set_option(MODEL_OPTION, model).await,
            EngineCommand::SetEffort(effort) => self.set_option(EFFORT_OPTION, effort).await,
            EngineCommand::Shutdown => Ok(()),
        }
    }

    /// `None` goes back to what the session opened on.
    async fn set_option(&mut self, option: &'static str, value: Option<String>) -> Result<()> {
        let Some(value) = value.or_else(|| self.initial.get(option).cloned()) else {
            return Ok(());
        };
        let params = json!({ "sessionId": self.session, "configId": option, "value": value });
        let id = self
            .rpc
            .request("session/set_config_option", params)
            .await?;
        self.asked.insert(id, Asked::Other(option));
        Ok(())
    }

    fn say(&self, event: AgentEvent) {
        let _ = self.output.send(EngineOutput::Event(event));
    }

    async fn message(&mut self, message: Incoming, answered: &Answered) -> Result<()> {
        match message {
            Incoming::Notification { method, params } => {
                if method == "session/update"
                    && let Some(update) = params.get("update")
                {
                    self.updated(update);
                }
                Ok(())
            }
            Incoming::Request { id, method, params } => {
                if method == "session/request_permission" {
                    self.permission(id, &params, answered).await
                } else {
                    // The files and terminals ACP lets an agent borrow from its client.
                    self.rpc
                        .refuse(&id, &format!("Cormux doesn't answer {method}"))
                        .await
                }
            }
            Incoming::Response { id, result } => {
                match self.asked.remove(&id) {
                    Some(Asked::Prompt) => self.prompt_answered(id, &result),
                    Some(Asked::Other(what)) => {
                        if let Err(error) = result {
                            log::warn!("antigravity {what}: {error}");
                        }
                    }
                    None => {}
                }
                Ok(())
            }
        }
    }

    fn updated(&mut self, update: &Value) {
        let kind = update.get("sessionUpdate").and_then(Value::as_str);
        let role = match kind {
            Some("agent_message_chunk") => MessageRole::Agent,
            Some("agent_thought_chunk") => MessageRole::Thought,
            Some("usage_update") => {
                self.usage = map::usage(update).or(self.usage);
                return;
            }
            _ => {
                if let Some(event) = map::update(update) {
                    self.speaking = None;
                    self.say(event);
                }
                return;
            }
        };
        let Some(text) = update.pointer("/content/text").and_then(Value::as_str) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let message = update.get("messageId").and_then(Value::as_str);
        let speaker = format!("{role:?}:{}", message.unwrap_or_default());
        // Two messages in a row would otherwise run together.
        let mut text = text.to_string();
        if self.speaking.as_ref().is_some_and(|last| *last != speaker) {
            text.insert_str(0, "\n\n");
        }
        self.speaking = Some(speaker);
        self.say(AgentEvent::MessageChunk { role, text });
    }

    /// A prompt has its answer. The turn is over once they all do; a failure among them is the
    /// turn's, whichever prompt it was.
    fn prompt_answered(&mut self, id: u64, result: &std::result::Result<Value, String>) {
        self.prompts.remove(&id);
        if let Some(spent) = result.as_ref().ok().and_then(map::spent) {
            self.spent.get_or_insert_default().add(spent);
        }
        let (reason, error) = map::turn_end(result);
        if reason != StopReason::EndTurn && self.failed.is_none() {
            self.failed = Some((reason, error));
        }
        if !self.prompts.is_empty() {
            return;
        }
        self.speaking = None;
        self.waiting.clear();
        let tokens = self.spent.take();
        if let Some((used_tokens, context_size)) = self.usage.take() {
            let _ = self.output.send(EngineOutput::Usage {
                used_tokens,
                context_size,
                turn_cost_usd: None,
                tokens,
            });
        }
        let (stop_reason, error) = self.failed.take().unwrap_or((StopReason::EndTurn, None));
        let _ = self.output.send(EngineOutput::TurnEnded {
            stop_reason,
            error,
            next_queued: false,
        });
    }

    /// Puts a permission request to the host, unless it's for one of the host's own tools that
    /// run without asking. An answer that never comes means the turn ended.
    async fn permission(
        &mut self,
        request: Value,
        params: &Value,
        answered: &Answered,
    ) -> Result<()> {
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let options = params.get("options").cloned().unwrap_or(Value::Null);
        let unasked = self.host.as_ref().is_some_and(|host| {
            map::mcp_call(&call).is_some_and(|(server, tool)| {
                server == host.server_name && host.allowed.iter().any(|allowed| allowed == tool)
            })
        });
        if unasked {
            return self.decide(&request, &options, true).await;
        }
        let tool = map::tool_use(&call);
        let id = format!("agy-{}", request.to_string().trim_matches('"'));
        let (respond, answer) = oneshot::channel();
        let asked = self
            .output
            .send(EngineOutput::Permission(PermissionRequest {
                id: id.clone(),
                tool_call_id: call
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                tool: tool.name(),
                role: tool.role.clone(),
                detail: tool.asks_about(),
                questions: Vec::new(),
                respond,
            }));
        if asked.is_err() {
            return Ok(());
        }
        self.waiting.insert(id.clone(), (request, options));
        let answered = answered.clone();
        tokio::spawn(async move {
            if let Ok(answer) = answer.await {
                let _ = answered.send((id, answer));
            }
        });
        Ok(())
    }

    async fn answered(&mut self, id: &str, answer: &PermissionAnswer) -> Result<()> {
        let Some((request, options)) = self.waiting.remove(id) else {
            return Ok(());
        };
        let allow = !matches!(answer, PermissionAnswer::Deny { .. });
        self.decide(&request, &options, allow).await
    }

    async fn decide(&mut self, request: &Value, options: &Value, allow: bool) -> Result<()> {
        let outcome = match map::permission_option(options, allow) {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.rpc
            .respond(request, json!({ "outcome": outcome }))
            .await
    }
}

fn content(prompt: &Prompt) -> Vec<Value> {
    let mut content = vec![json!({ "type": "text", "text": prompt.text })];
    content.extend(prompt.images.iter().map(
        |image| json!({ "type": "image", "mimeType": image.media_type, "data": image.data_base64 }),
    ));
    content
}

#[cfg(test)]
mod tests;
