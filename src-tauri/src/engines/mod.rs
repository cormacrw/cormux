//! Agent engines behind one interface: launch one with a [`LaunchConfig`], send it
//! [`EngineCommand`]s, and read back engine-neutral [`EngineOutput`]. What an engine's own
//! vocabulary means (its tool names, how it names MCP tools, its CLI flags) stays in its adapter.

mod antigravity;
mod child;
mod claude;
mod codex;
mod command;
mod detect;
mod events;
mod mcp_http;
pub mod models;
pub mod prompt;
mod rpc;
mod words;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::{RwLock, mpsc, oneshot};

pub use crate::model::AgentQuestion;
#[cfg(test)]
pub use claude::ClaudeEngines;
#[cfg(not(test))]
use claude::ClaudeEngines;
pub use claude::saved::{SavedCall, restore_call, restore_permission_tool};
pub use command::EngineCommand;
pub use detect::{EngineStatus, detect_engines};
pub use events::{AgentEvent, EngineKind, MessageRole, ToolCallStatus, ToolRole};
pub use models::{EngineOptions, ModelOption, ThreadModels, static_efforts, static_models};

use crate::error::Result;
use crate::shell_env::ShellEnv;

#[derive(Debug, Clone, Default)]
pub struct LaunchConfig {
    pub engine: EngineKind,
    /// The thread the session serves, for its logs.
    pub thread_id: String,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub resume: Option<String>,
    /// Told to the agent once, at the start of the session.
    pub instructions: String,
    pub host_tools: Option<HostToolsConfig>,
}

/// Tools the host serves itself, over the session's own connection.
#[derive(Debug, Clone, Default)]
pub struct HostToolsConfig {
    pub server_name: String,
    /// Tools that run without asking the user.
    pub allowed: Vec<String>,
    /// Tools the session must not offer.
    pub disallowed: Vec<String>,
    /// What the agent is told about the tools.
    pub instructions: String,
}

/// A running engine: where its commands go, and its process group so quitting can kill it.
pub struct EngineHandle {
    pub commands: mpsc::UnboundedSender<EngineCommand>,
    pub pgid: Option<u32>,
    /// The longest the engine takes to go down after `Shutdown`: it drops `commands`' receiver
    /// once it has.
    pub stops_within: std::time::Duration,
}

/// What an engine reports, in the order it happened.
#[derive(Debug)]
pub enum EngineOutput {
    Event(AgentEvent),
    /// The tokens a turn left in context, and what that turn cost on its own.
    Usage {
        used_tokens: u64,
        context_size: u64,
        turn_cost_usd: Option<f64>,
        /// What the turn spent, for the usage log; `None` when the engine didn't say.
        tokens: Option<TurnTokens>,
    },
    /// The engine waits for the answer.
    Permission(PermissionRequest),
    /// A message for one of the host's tool servers, waiting for its reply.
    HostTool(HostToolCall),
    /// The turn is over. `next_queued`: the engine already has a prompt it hasn't started, and
    /// starts the next turn on it by itself.
    TurnEnded {
        stop_reason: crate::model::StopReason,
        error: Option<String>,
        next_queued: bool,
    },
    Exited,
}

/// The tokens one turn spent, across every model call in it. `input` excludes what was read from
/// or written to the prompt cache, which are counted on their own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct TurnTokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Output spent reasoning, where the engine counts it apart; already part of `output`.
    pub reasoning: u64,
}

impl TurnTokens {
    pub fn add(&mut self, other: TurnTokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.reasoning += other.reasoning;
    }

    /// What was spent between `earlier` and this running total.
    pub fn since(self, earlier: TurnTokens) -> TurnTokens {
        TurnTokens {
            input: self.input.saturating_sub(earlier.input),
            output: self.output.saturating_sub(earlier.output),
            cache_read: self.cache_read.saturating_sub(earlier.cache_read),
            cache_write: self.cache_write.saturating_sub(earlier.cache_write),
            reasoning: self.reasoning.saturating_sub(earlier.reasoning),
        }
    }
}

/// An agent asking to use a tool, or asking the user something.
#[derive(Debug)]
pub struct PermissionRequest {
    pub id: String,
    pub tool_call_id: Option<String>,
    /// The tool as words.
    pub tool: String,
    pub role: ToolRole,
    pub detail: Option<String>,
    /// What the agent is asking; empty for a request to use a tool.
    pub questions: Vec<AgentQuestion>,
    /// Dropped unanswered once the turn is over, when the engine has stopped waiting.
    pub respond: oneshot::Sender<PermissionAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionAnswer {
    Allow,
    Deny {
        message: String,
    },
    /// The user's answers, keyed by question text.
    Answer {
        answers: BTreeMap<String, String>,
    },
}

#[derive(Debug)]
pub struct HostToolCall {
    pub server: String,
    /// One JSON-RPC message.
    pub message: Value,
    pub respond: oneshot::Sender<Value>,
}

pub type Launching<'a> = Pin<Box<dyn Future<Output = Result<EngineHandle>> + Send + 'a>>;
pub type Listing<'a> = Pin<Box<dyn Future<Output = EngineOptions> + Send + 'a>>;

/// Starts engines. The app launches the CLIs on this Mac; tests launch fakes.
pub trait Engines: Send + Sync {
    /// Starts a session of `config.engine` that reports through `output`. The caller is already
    /// reading it: a session can need its host's tools answered before it's up.
    fn launch(
        &self,
        config: LaunchConfig,
        output: mpsc::UnboundedSender<EngineOutput>,
    ) -> Launching<'_>;

    /// The models and effort levels a thread on `engine` can pick from.
    fn options(&self, engine: EngineKind) -> Listing<'_> {
        let _ = engine;
        Box::pin(async { EngineOptions::claude() })
    }
}

/// The engines on this Mac, each launched from the login shell's PATH in its environment.
pub struct InstalledEngines {
    env: Arc<RwLock<ShellEnv>>,
    claude: ClaudeEngines,
    codex: codex::CodexEngines,
    antigravity: antigravity::AntigravityEngines,
    /// What each CLI said it offers, asked once: Codex and Antigravity list their models
    /// themselves, and they change with the account and the CLI's version.
    listed: std::sync::Mutex<std::collections::HashMap<EngineKind, EngineOptions>>,
}

impl InstalledEngines {
    pub fn new(env: Arc<RwLock<ShellEnv>>) -> Self {
        Self {
            claude: ClaudeEngines::new(env.clone()),
            codex: codex::CodexEngines::new(env.clone()),
            antigravity: antigravity::AntigravityEngines::new(env.clone()),
            env,
            listed: Default::default(),
        }
    }
}

impl Engines for InstalledEngines {
    fn launch(
        &self,
        config: LaunchConfig,
        output: mpsc::UnboundedSender<EngineOutput>,
    ) -> Launching<'_> {
        match config.engine {
            EngineKind::Claude => self.claude.launch(config, output),
            EngineKind::Codex => self.codex.launch(config, output),
            EngineKind::Antigravity => self.antigravity.launch(config, output),
        }
    }

    fn options(&self, engine: EngineKind) -> Listing<'_> {
        Box::pin(async move {
            let known = self
                .listed
                .lock()
                .ok()
                .and_then(|listed| listed.get(&engine).cloned());
            if let Some(known) = known {
                return known;
            }
            let env = self.env.read().await.clone();
            let models = match engine {
                EngineKind::Claude => return EngineOptions::claude(),
                EngineKind::Codex => codex::list_models(&env).await,
                EngineKind::Antigravity => antigravity::list_models(&env).await,
            };
            let efforts = match engine {
                EngineKind::Antigravity => antigravity::efforts(),
                _ => static_efforts(),
            };
            match models {
                Ok(models) => {
                    let options = EngineOptions {
                        models: models::newest_versions(models),
                        efforts,
                    };
                    if let Ok(mut listed) = self.listed.lock() {
                        listed.insert(engine, options.clone());
                    }
                    options
                }
                // Not kept, so the next look asks again.
                Err(error) => {
                    log::warn!("listing {}'s models: {error}", engine.label());
                    EngineOptions {
                        models: Vec::new(),
                        efforts,
                    }
                }
            }
        })
    }
}

/// Hands one message for the host's tool server to the host and waits for its reply. A host
/// that has gone away gets the engine an error rather than a hang.
pub(crate) async fn ask_host(
    host: &mpsc::UnboundedSender<EngineOutput>,
    server: String,
    message: Value,
) -> Value {
    let id = message.get("id").cloned();
    let (respond, reply) = oneshot::channel();
    let asked = host.send(EngineOutput::HostTool(HostToolCall {
        server,
        message,
        respond,
    }));
    match (asked, reply.await) {
        (Ok(()), Ok(reply)) => reply,
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32603, "message": "Cormux is not answering" },
        }),
    }
}

#[cfg(test)]
mod live_tests {
    //! Against the real CLIs, signed in on this Mac: `cargo test -- --ignored live_`. Each
    //! spends a couple of small turns on the engine's default model.

    use std::time::Duration;

    use super::*;
    use crate::model::StopReason;

    fn installed() -> InstalledEngines {
        InstalledEngines::new(Arc::new(RwLock::new(ShellEnv::new())))
    }

    /// One turn: what the agent said, and the session it said it in.
    async fn turn(engine: EngineKind, resume: Option<String>, prompt: &str) -> (String, String) {
        let dir = tempfile::tempdir().unwrap();
        let (sender, mut output) = mpsc::unbounded_channel();
        let config = LaunchConfig {
            engine,
            thread_id: "live".into(),
            cwd: dir.path().to_path_buf(),
            resume,
            instructions: "Answer in as few words as you can.".into(),
            ..LaunchConfig::default()
        };
        let handle = installed().launch(config, sender).await.unwrap();
        handle
            .commands
            .send(EngineCommand::Prompt(prompt.into()))
            .unwrap();
        let (mut said, mut session) = (String::new(), String::new());
        loop {
            let reported = tokio::time::timeout(Duration::from_secs(120), output.recv())
                .await
                .expect("the engine reports within 120s")
                .expect("the engine is still running");
            match reported {
                EngineOutput::Event(AgentEvent::SessionStarted { session_id }) => {
                    session = session_id;
                }
                EngineOutput::Event(AgentEvent::MessageChunk {
                    role: MessageRole::Agent,
                    text,
                }) => said.push_str(&text),
                EngineOutput::Permission(request) => {
                    let _ = request.respond.send(PermissionAnswer::Allow);
                }
                EngineOutput::TurnEnded {
                    stop_reason, error, ..
                } => {
                    assert_eq!(stop_reason, StopReason::EndTurn, "{error:?}");
                    break;
                }
                _ => {}
            }
        }
        let _ = handle.commands.send(EngineCommand::Shutdown);
        tokio::time::timeout(handle.stops_within, handle.commands.closed())
            .await
            .expect("the engine stops in the time it said");
        (said, session)
    }

    async fn remembers_across_processes(engine: EngineKind) {
        let (_, session) = turn(engine, None, "Remember the word PINEAPPLE. Say OK.").await;
        assert!(!session.is_empty());
        let (said, resumed) = turn(
            engine,
            Some(session.clone()),
            "Which word did I ask you to remember?",
        )
        .await;
        assert_eq!(resumed, session);
        assert!(said.to_uppercase().contains("PINEAPPLE"), "{said}");
    }

    #[tokio::test]
    #[ignore = "needs a signed-in `codex`"]
    async fn live_codex_resumes_its_session_in_a_new_process() {
        remembers_across_processes(EngineKind::Codex).await;
    }

    #[tokio::test]
    #[ignore = "needs a signed-in `agy`"]
    async fn live_antigravity_resumes_its_session_in_a_new_process() {
        remembers_across_processes(EngineKind::Antigravity).await;
    }

    #[tokio::test]
    #[ignore = "needs `codex` and `agy`, signed in"]
    async fn live_engines_list_their_own_models() {
        let engines = installed();
        for engine in [EngineKind::Codex, EngineKind::Antigravity] {
            let options = engines.options(engine).await;
            assert!(!options.models.is_empty(), "{engine:?} listed no models");
            assert!(!options.efforts.is_empty());
            println!("{engine:?}: {:?}", options.models);
        }
    }
}
