//! JSON-RPC over a CLI's stdin and stdout, both ways: the host calls the CLI, and the CLI calls
//! the host back (for approvals, for the host's tools). Codex's app server and Antigravity's
//! ACP server both speak it; Codex leaves the `jsonrpc` field out.

use std::collections::VecDeque;

use serde_json::{Value, json};

use tokio::time::timeout;

use super::child::{ChildSpec, HANDSHAKE_TIMEOUT, JsonChild};
use crate::error::{Error, Result};

/// Whether messages carry `"jsonrpc": "2.0"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    JsonRpc,
    /// Codex's app server: the same messages without the version field.
    Bare,
}

/// A message from the CLI.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// The CLI asks the host something and waits for `respond`.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// The answer to one of the host's own requests.
    Response {
        id: u64,
        result: std::result::Result<Value, String>,
    },
}

pub struct Rpc {
    child: JsonChild,
    framing: Framing,
    next_id: u64,
    /// Messages that arrived while `call` waited for its own answer, oldest first.
    backlog: VecDeque<Incoming>,
}

impl Rpc {
    pub fn spawn(spec: ChildSpec, framing: Framing) -> Result<Self> {
        Ok(Self {
            child: JsonChild::spawn(spec)?,
            framing,
            next_id: 0,
            backlog: VecDeque::new(),
        })
    }

    /// Runs a session's opening handshake, which gets [`HANDSHAKE_TIMEOUT`]. A CLI that fails
    /// it or takes longer is stopped. `engine` is the CLI as the error names it.
    pub async fn open<T>(
        &mut self,
        engine: &str,
        handshake: impl AsyncFnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let opened = match timeout(HANDSHAKE_TIMEOUT, handshake(self)).await {
            Ok(opened) => opened,
            Err(_) => Err(Error::Engine(format!(
                "timed out waiting for {engine} to start"
            ))),
        };
        if opened.is_err() {
            self.shutdown().await;
        }
        opened
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.pid()
    }

    pub async fn shutdown(&mut self) {
        self.child.shutdown().await;
    }

    /// Sends a request and returns its id; the answer arrives from `next` as a `Response`.
    pub async fn request(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "id": id, "method": method, "params": params }))
            .await?;
        Ok(id)
    }

    pub async fn notify(&mut self, method: &str, params: Option<Value>) -> Result<()> {
        let mut message = json!({ "method": method });
        if let Some(params) = params {
            message["params"] = params;
        }
        self.send(message).await
    }

    pub async fn respond(&mut self, id: &Value, result: Value) -> Result<()> {
        self.send(json!({ "id": id, "result": result })).await
    }

    pub async fn refuse(&mut self, id: &Value, message: &str) -> Result<()> {
        self.send(json!({ "id": id, "error": { "code": -32601, "message": message } }))
            .await
    }

    /// Sends a request and waits for its answer. For a session's handshake, before anything
    /// races it; what else arrives meanwhile is kept for `next`.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let sent = self.request(method, params).await?;
        loop {
            match self.read().await? {
                Some(Incoming::Response { id, result }) if id == sent => {
                    return result.map_err(|error| Error::Engine(format!("{method}: {error}")));
                }
                Some(other) => self.backlog.push_back(other),
                None => {
                    return Err(Error::Engine(format!(
                        "the engine exited before answering {method}"
                    )));
                }
            }
        }
    }

    /// The next message, or `None` once the CLI's stdout closes. Cancel safe.
    pub async fn next(&mut self) -> Result<Option<Incoming>> {
        if let Some(waiting) = self.backlog.pop_front() {
            return Ok(Some(waiting));
        }
        self.read().await
    }

    async fn read(&mut self) -> Result<Option<Incoming>> {
        loop {
            let Some(message) = self.child.read().await? else {
                return Ok(None);
            };
            if let Some(incoming) = decode(message) {
                return Ok(Some(incoming));
            }
        }
    }

    async fn send(&mut self, mut message: Value) -> Result<()> {
        if self.framing == Framing::JsonRpc {
            message["jsonrpc"] = json!("2.0");
        }
        self.child.write(&message).await
    }
}

fn decode(mut message: Value) -> Option<Incoming> {
    let id = message.get("id").filter(|id| !id.is_null()).cloned();
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let params = message
        .get_mut("params")
        .map(Value::take)
        .unwrap_or(Value::Null);
    match (id, method) {
        (Some(id), Some(method)) => Some(Incoming::Request { id, method, params }),
        (None, Some(method)) => Some(Incoming::Notification { method, params }),
        (Some(id), None) => {
            let result = match message.get_mut("error") {
                Some(error) if !error.is_null() => Err(error
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_string)),
                _ => Ok(message
                    .get_mut("result")
                    .map(Value::take)
                    .unwrap_or(Value::Null)),
            };
            // An answer to an id the host never sent (it only sends numbers) is nobody's.
            Some(Incoming::Response {
                id: id.as_u64()?,
                result,
            })
        }
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_told_apart_by_their_id_and_method() {
        assert_eq!(
            decode(json!({ "id": "7", "method": "ask", "params": { "a": 1 } })),
            Some(Incoming::Request {
                id: json!("7"),
                method: "ask".into(),
                params: json!({ "a": 1 }),
            })
        );
        assert_eq!(
            decode(json!({ "jsonrpc": "2.0", "method": "tell" })),
            Some(Incoming::Notification {
                method: "tell".into(),
                params: Value::Null,
            })
        );
        assert_eq!(
            decode(json!({ "id": 3, "result": { "ok": true } })),
            Some(Incoming::Response {
                id: 3,
                result: Ok(json!({ "ok": true })),
            })
        );
        assert_eq!(
            decode(json!({ "id": 4, "error": { "code": -32600, "message": "no active turn" } })),
            Some(Incoming::Response {
                id: 4,
                result: Err("no active turn".into()),
            })
        );
        assert_eq!(decode(json!({ "stray": true })), None);
    }
}
