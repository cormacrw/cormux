//! Antigravity's ACP session updates as the thread shows them. Nothing outside this adapter
//! knows an Antigravity tool name or an ACP status word.

use serde_json::Value;

use crate::engines::TurnTokens;
use crate::engines::events::{
    AgentEvent, EditVerb, PlanStep, PlanStepStatus, ToolCallStatus, ToolRole,
};
use crate::engines::words::{humanize, output_tail};
use crate::model::StopReason;

/// The tool Antigravity calls an MCP server's tool through.
const MCP_TOOL: &str = "call_mcp_tool";

/// A tool call as the thread shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub role: ToolRole,
    /// The command for a shell call, otherwise the tool as words.
    pub title: String,
    pub detail: Option<String>,
    pub locations: Vec<String>,
}

impl ToolUse {
    /// What a permission request names: the command, or the file a tool would touch.
    pub fn asks_about(&self) -> Option<String> {
        match &self.role {
            ToolRole::Command { command, .. } => (!command.is_empty()).then(|| command.clone()),
            _ => self.locations.first().cloned(),
        }
    }

    /// The tool as words, for a permission card.
    pub fn name(&self) -> String {
        match &self.role {
            ToolRole::Command { .. } => "Shell".into(),
            _ => self.title.clone(),
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// A tool's input field, whichever way its name is cased (`Path`, `path`).
fn input<'a>(call: &'a Value, key: &str) -> Option<&'a str> {
    let fields = call.get("rawInput")?.as_object()?;
    fields
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .and_then(|(_, value)| value.as_str())
        .filter(|value| !value.is_empty())
}

/// The MCP server and tool a call names, when it is one.
pub fn mcp_call(call: &Value) -> Option<(&str, &str)> {
    (text(call, "name") == MCP_TOOL).then_some(())?;
    Some((input(call, "ServerName")?, input(call, "ToolName")?))
}

/// A `tool_call` update, or the `toolCall` of a permission request, as a tool call.
pub fn tool_use(call: &Value) -> ToolUse {
    let name = text(call, "name");
    let title = text(call, "title");
    let locations: Vec<String> = call
        .get("locations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|location| text(location, "path").to_string())
        .filter(|path| !path.is_empty())
        .collect();
    let path = input(call, "Path")
        .map(str::to_string)
        .or(locations.first().cloned());
    let named = |role: ToolRole, title: &str, detail: Option<String>| ToolUse {
        role,
        title: title.to_string(),
        detail,
        locations: locations.clone(),
    };
    if let Some((server, tool)) = mcp_call(call) {
        let (server, action) = (humanize(server), humanize(tool));
        return named(
            ToolRole::Mcp {
                server: server.clone(),
                action: action.clone(),
            },
            &format!("{server}: {action}"),
            None,
        );
    }
    match text(call, "kind") {
        "read" => named(ToolRole::Read, "Read", path),
        "edit" | "delete" | "move" => {
            let (verb, title) = if text(call, "kind") == "delete" || name.contains("delete") {
                (EditVerb::Deleted, "Delete")
            } else if name.contains("write") || name.contains("create") {
                (EditVerb::Created, "Write")
            } else {
                (EditVerb::Edited, "Edit")
            };
            named(ToolRole::Edit { verb }, title, path)
        }
        "search" => {
            let query = input(call, "Query").or_else(|| input(call, "Pattern"));
            named(
                ToolRole::Search,
                "Search",
                query.map(str::to_string).or(path),
            )
        }
        "execute" => {
            let command = input(call, "CommandLine").unwrap_or(title).to_string();
            let description = input(call, "toolSummary").map(str::to_string);
            ToolUse {
                role: ToolRole::Command {
                    command: command.clone(),
                    description: description.clone(),
                },
                title: command,
                detail: description,
                locations: Vec::new(),
            }
        }
        "fetch" => {
            let query = input(call, "Query");
            match (query, input(call, "Url")) {
                (Some(query), None) => named(
                    ToolRole::WebSearch {
                        query: query.to_string(),
                    },
                    "Web search",
                    Some(query.to_string()),
                ),
                (_, url) => {
                    let url = url.unwrap_or(title).to_string();
                    named(ToolRole::Fetch { url: url.clone() }, "Web fetch", Some(url))
                }
            }
        }
        _ => {
            let words = if name.is_empty() {
                title.to_string()
            } else {
                humanize(name)
            };
            named(
                ToolRole::Other {
                    name: words.clone(),
                },
                &words,
                None,
            )
        }
    }
}

fn status(update: &Value) -> Option<ToolCallStatus> {
    Some(match update.get("status")?.as_str()? {
        "pending" => ToolCallStatus::Pending,
        "in_progress" => ToolCallStatus::InProgress,
        "completed" => ToolCallStatus::Completed,
        "failed" => ToolCallStatus::Failed,
        _ => return None,
    })
}

/// What a command printed, from the update that ends it.
fn output(update: &Value) -> Option<String> {
    if let Some(printed) = update.pointer("/rawOutput/output").and_then(Value::as_str) {
        return output_tail(printed);
    }
    let blocks = update.get("content")?.as_array()?;
    let printed: Vec<&str> = blocks
        .iter()
        .filter_map(|block| block.pointer("/content/text").and_then(Value::as_str))
        .collect();
    output_tail(&printed.join("\n"))
}

/// One `session/update` as timeline events. Usage and the session's own bookkeeping
/// (`available_commands_update`, `session_info_update`) aren't any.
pub fn update(update: &Value) -> Option<AgentEvent> {
    let id = text(update, "toolCallId").to_string();
    match text(update, "sessionUpdate") {
        "tool_call" => {
            let tool = tool_use(update);
            Some(AgentEvent::ToolCall {
                id,
                title: tool.title,
                role: tool.role,
                status: status(update).unwrap_or(ToolCallStatus::InProgress),
                locations: tool.locations,
                detail: tool.detail,
                hidden: false,
                parent_id: None,
            })
        }
        "tool_call_update" => {
            let status = status(update);
            let ended = matches!(
                status,
                Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
            );
            // A read's output is the file; only a command's is worth keeping.
            let ran = text(update, "kind") == "execute" && mcp_call(update).is_none();
            Some(AgentEvent::ToolCallUpdate {
                id,
                title: None,
                status,
                locations: Vec::new(),
                output: (ended && ran).then(|| output(update)).flatten(),
            })
        }
        "plan" => {
            let entries = update.get("entries").and_then(Value::as_array);
            Some(AgentEvent::Plan {
                entries: entries
                    .into_iter()
                    .flatten()
                    .map(|entry| PlanStep {
                        content: text(entry, "content").to_string(),
                        status: match text(entry, "status") {
                            "in_progress" => PlanStepStatus::InProgress,
                            "completed" => PlanStepStatus::Completed,
                            _ => PlanStepStatus::Pending,
                        },
                    })
                    .collect(),
            })
        }
        _ => None,
    }
}

/// `usage_update`: the tokens in context, and the window.
pub fn usage(update: &Value) -> Option<(u64, u64)> {
    let used = update.get("used")?.as_u64()?;
    Some((
        used,
        update.get("size").and_then(Value::as_u64).unwrap_or(0),
    ))
}

/// What a `session/prompt` answer says the prompt spent, in ACP's optional `usage`.
pub fn spent(result: &Value) -> Option<TurnTokens> {
    let usage = result.get("usage")?.as_object()?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    Some(TurnTokens {
        input: count("inputTokens"),
        output: count("outputTokens"),
        cache_read: count("cachedReadTokens"),
        cache_write: count("cachedWriteTokens"),
        reasoning: count("thoughtTokens"),
    })
}

/// How a `session/prompt` answer says its turn ended.
pub fn turn_end(result: &std::result::Result<Value, String>) -> (StopReason, Option<String>) {
    let reason = match result {
        Ok(result) => text(result, "stopReason"),
        Err(error) => return (StopReason::failed(None), Some(error.clone())),
    };
    match reason {
        "end_turn" | "" => (StopReason::EndTurn, None),
        "cancelled" => (StopReason::failed(Some("interrupted".into())), None),
        "refusal" => (
            StopReason::failed(Some(reason.into())),
            Some("The model declined to continue.".into()),
        ),
        "max_tokens" | "max_turn_requests" => (
            StopReason::failed(Some(reason.into())),
            Some("The turn stopped at its limit before the agent finished.".into()),
        ),
        other => (StopReason::failed(Some(other.into())), None),
    }
}

/// The option of a permission request that allows or refuses it this once.
pub fn permission_option(options: &Value, allow: bool) -> Option<String> {
    let options = options.as_array()?;
    let (once, any) = if allow {
        ("allow_once", "allow")
    } else {
        ("reject_once", "reject")
    };
    let kind = |option: &&Value| text(option, "kind").to_string();
    options
        .iter()
        .find(|option| kind(option) == once)
        .or_else(|| options.iter().find(|option| kind(option).starts_with(any)))
        .map(|option| text(option, "optionId").to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_tool_gets_its_role_from_its_kind_and_input() {
        let read = json!({
            "sessionUpdate": "tool_call", "toolCallId": "c1", "name": "read_file", "kind": "read",
            "title": "File ../../a.txt", "locations": [{ "path": "/w/a.txt" }],
            "rawInput": { "Path": "/w/a.txt" }, "status": "in_progress",
        });
        let tool = tool_use(&read);
        assert_eq!(tool.role, ToolRole::Read);
        assert_eq!(tool.title, "Read");
        assert_eq!(tool.detail.as_deref(), Some("/w/a.txt"));
        assert_eq!(tool.asks_about().as_deref(), Some("/w/a.txt"));

        let run = json!({
            "name": "run_command", "kind": "execute", "title": "echo probe > b.txt",
            "rawInput": { "CommandLine": "echo probe > b.txt", "toolSummary": "Write probe to b.txt" },
        });
        let tool = tool_use(&run);
        assert_eq!(
            tool.role,
            ToolRole::Command {
                command: "echo probe > b.txt".into(),
                description: Some("Write probe to b.txt".into()),
            }
        );
        assert_eq!(tool.name(), "Shell");
        assert_eq!(tool.asks_about().as_deref(), Some("echo probe > b.txt"));

        let edit = json!({
            "name": "edit_file", "kind": "edit", "title": "File a.txt",
            "locations": [{ "path": "/w/a.txt" }], "rawInput": { "Path": "/w/a.txt" },
        });
        assert_eq!(
            tool_use(&edit).role,
            ToolRole::Edit {
                verb: EditVerb::Edited
            }
        );
        let write =
            json!({ "name": "write_to_file", "kind": "edit", "rawInput": { "Path": "/w/n.txt" } });
        assert_eq!(
            tool_use(&write).role,
            ToolRole::Edit {
                verb: EditVerb::Created
            }
        );

        let mcp = json!({
            "name": "call_mcp_tool", "kind": "execute", "title": "MCP Tool get_thread",
            "rawInput": { "Arguments": {}, "ServerName": "cormux", "ToolName": "get_thread" },
        });
        assert_eq!(mcp_call(&mcp), Some(("cormux", "get_thread")));
        assert_eq!(
            tool_use(&mcp).role,
            ToolRole::Mcp {
                server: "Cormux".into(),
                action: "Get thread".into(),
            }
        );

        let other = json!({ "name": "browser_subagent", "kind": "other", "title": "Browse" });
        assert_eq!(
            tool_use(&other).role,
            ToolRole::Other {
                name: "Browser subagent".into()
            }
        );
    }

    #[test]
    fn a_finished_command_keeps_what_it_printed_and_a_read_does_not() {
        let ran = json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c2", "name": "run_command",
            "kind": "execute", "status": "completed",
            "rawOutput": { "output": "2 passed\n", "exit_code": 0 },
        });
        let Some(AgentEvent::ToolCallUpdate { status, output, .. }) = update(&ran) else {
            panic!("an update");
        };
        assert_eq!(status, Some(ToolCallStatus::Completed));
        assert_eq!(output.as_deref(), Some("2 passed"));

        let read = json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "kind": "read",
            "status": "completed", "rawOutput": "1: hello",
            "content": [{ "type": "content", "content": { "type": "text", "text": "1: hello" } }],
        });
        let Some(AgentEvent::ToolCallUpdate { output, .. }) = update(&read) else {
            panic!("an update");
        };
        assert_eq!(output, None);
        assert_eq!(
            update(&json!({ "sessionUpdate": "usage_update", "used": 1 })),
            None
        );
    }

    #[test]
    fn a_turn_ends_as_its_stop_reason_says() {
        assert_eq!(
            turn_end(&Ok(json!({ "stopReason": "end_turn" }))),
            (StopReason::EndTurn, None)
        );
        assert_eq!(
            turn_end(&Ok(json!({ "stopReason": "cancelled" }))).0,
            StopReason::Failed("interrupted".into())
        );
        let (reason, error) = turn_end(&Err("Authentication required".into()));
        assert_eq!(reason, StopReason::Failed("error".into()));
        assert_eq!(error.as_deref(), Some("Authentication required"));
    }

    #[test]
    fn a_permission_is_answered_with_the_once_option() {
        let options = json!([
            { "optionId": "always", "name": "Always", "kind": "allow_always" },
            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
        ]);
        assert_eq!(permission_option(&options, true).as_deref(), Some("allow"));
        assert_eq!(permission_option(&options, false).as_deref(), Some("deny"));
        let only_always = json!([{ "optionId": "always", "kind": "allow_always" }]);
        assert_eq!(
            permission_option(&only_always, true).as_deref(),
            Some("always")
        );
        assert_eq!(permission_option(&only_always, false), None);
    }
}
