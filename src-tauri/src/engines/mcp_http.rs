//! The host's tools as an MCP server on a loopback port, for an engine that can only reach an
//! MCP server by URL (Antigravity). Claude and Codex are served over their own connection.
//!
//! It is MCP's streamable HTTP at its plainest: each POST carries one JSON-RPC message and gets
//! its answer back as JSON. One endpoint serves one session, at a path only that session is
//! told, so whoever calls it is that session's thread.

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{EngineOutput, ask_host};
use crate::error::{Error, Result};

const MAX_HEADERS: usize = 64 * 1024;
const MAX_BODY: usize = 16 * 1024 * 1024;

/// A session's endpoint, served until this is dropped.
pub struct McpEndpoint {
    pub url: String,
    serving: JoinHandle<()>,
}

impl Drop for McpEndpoint {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl McpEndpoint {
    /// Serves `server`'s messages to the host behind `host`.
    pub async fn serve(server: String, host: mpsc::UnboundedSender<EngineOutput>) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| Error::Engine(format!("serving the host's tools: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| Error::Engine(error.to_string()))?
            .port();
        let path = format!("/mcp/{}", uuid::Uuid::new_v4().simple());
        let url = format!("http://127.0.0.1:{port}{path}");
        let serving = tokio::spawn(async move {
            // Its connections' tasks end with their sockets, or with the session's CLI.
            while let Ok((stream, _)) = listener.accept().await {
                let (server, host, path) = (server.clone(), host.clone(), path.clone());
                tokio::spawn(async move {
                    if let Err(error) = connection(stream, &path, &server, &host).await {
                        log::debug!("mcp endpoint: {error}");
                    }
                });
            }
        });
        Ok(Self { url, serving })
    }
}

struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
}

async fn connection(
    stream: TcpStream,
    path: &str,
    server: &str,
    host: &mpsc::UnboundedSender<EngineOutput>,
) -> std::io::Result<()> {
    let mut stream = BufReader::new(stream);
    while let Some(request) = read_request(&mut stream).await? {
        let (status, body) = answer(&request, path, server, host).await;
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.get_mut().write_all(head.as_bytes()).await?;
        stream.get_mut().write_all(&body).await?;
        stream.get_mut().flush().await?;
    }
    Ok(())
}

/// The next request on a kept-alive connection, or `None` once the client hangs up.
async fn read_request(stream: &mut BufReader<TcpStream>) -> std::io::Result<Option<Request>> {
    let invalid =
        |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string());
    let mut line = String::new();
    if stream.read_line(&mut line).await? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Err(invalid("not an HTTP request"));
    };
    let (method, path) = (method.to_string(), path.to_string());
    let mut length = 0_usize;
    let mut read = line.len();
    loop {
        line.clear();
        if stream.read_line(&mut line).await? == 0 {
            return Ok(None);
        }
        read += line.len();
        if read > MAX_HEADERS {
            return Err(invalid("headers too long"));
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().map_err(|_| invalid("bad length"))?;
        }
    }
    if length > MAX_BODY {
        return Err(invalid("body too long"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(Some(Request { method, path, body }))
}

async fn answer(
    request: &Request,
    path: &str,
    server: &str,
    host: &mpsc::UnboundedSender<EngineOutput>,
) -> (&'static str, Vec<u8>) {
    if request.path != path {
        return ("404 Not Found", Vec::new());
    }
    if request.method != "POST" {
        // No server-sent stream to open, and no session to close.
        return ("405 Method Not Allowed", Vec::new());
    }
    let Ok(message) = serde_json::from_slice::<Value>(&request.body) else {
        return ("400 Bad Request", Vec::new());
    };
    let asks = message.get("method").is_some() && message.get("id").is_some_and(|id| !id.is_null());
    if !asks {
        // A notification, which waits for nothing.
        return ("202 Accepted", Vec::new());
    }
    let reply = ask_host(host, server.to_string(), message).await;
    ("200 OK", reply.to_string().into_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    async fn post(url: &str, body: &Value) -> reqwest::Response {
        reqwest::Client::new()
            .post(url)
            .json(body)
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_request_is_answered_by_the_host_and_a_notification_just_accepted() {
        let (host, mut asked) = mpsc::unbounded_channel();
        let endpoint = McpEndpoint::serve("cormux".into(), host).await.unwrap();
        tokio::spawn(async move {
            while let Some(EngineOutput::HostTool(call)) = asked.recv().await {
                assert_eq!(call.server, "cormux");
                let reply = json!({ "jsonrpc": "2.0", "id": call.message["id"], "result": { "tools": [] } });
                let _ = call.respond.send(reply);
            }
        });

        let listed = post(
            &endpoint.url,
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
        )
        .await;
        assert_eq!(listed.status(), 200);
        let listed: Value = listed.json().await.unwrap();
        assert_eq!(
            listed,
            json!({ "jsonrpc": "2.0", "id": 3, "result": { "tools": [] } })
        );

        let notified = post(
            &endpoint.url,
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        assert_eq!(notified.status(), 202);
    }

    #[tokio::test]
    async fn only_the_sessions_own_path_is_served() {
        let (host, _asked) = mpsc::unbounded_channel();
        let endpoint = McpEndpoint::serve("cormux".into(), host).await.unwrap();
        let elsewhere = endpoint.url.rsplit_once('/').unwrap().0.to_string() + "/guess";
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        assert_eq!(post(&elsewhere, &message).await.status(), 404);
        let got = reqwest::get(&endpoint.url).await.unwrap();
        assert_eq!(got.status(), 405);
    }
}
