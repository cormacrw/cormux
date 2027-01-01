//! Codex's thread items as the thread shows them. Nothing outside this adapter knows an item
//! type or a Codex status word.

use serde_json::Value;

use crate::engines::TurnTokens;
use crate::engines::events::{
    AgentEvent, EditVerb, PlanStep, PlanStepStatus, ToolCallStatus, ToolRole,
};
use crate::engines::words::{humanize, output_tail};
use crate::model::{AgentQuestion, QuestionOption, StopReason};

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
    /// What a permission request names: the command, or the file a change would touch.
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

/// The item as a tool call, for the items that are one. Messages, reasoning and the user's own
/// prompt aren't. `host_server` names the server the host's own tools are shown under.
pub fn tool_use(item: &Value, host_server: &str) -> Option<ToolUse> {
    let named = |role: ToolRole, title: &str, detail: Option<&str>| ToolUse {
        role,
        title: title.to_string(),
        detail: detail
            .filter(|detail| !detail.is_empty())
            .map(str::to_string),
        locations: Vec::new(),
    };
    Some(match text(item, "type") {
        "commandExecution" => command_use(
            text(item, "command"),
            item.get("commandActions").and_then(Value::as_array),
        ),
        "fileChange" => file_change_use(item.get("changes").and_then(Value::as_array)),
        "mcpToolCall" => mcp_use(text(item, "server"), text(item, "tool")),
        "dynamicToolCall" => mcp_use(host_server, text(item, "tool")),
        "webSearch" => {
            let query = text(item, "query");
            named(
                ToolRole::WebSearch {
                    query: query.to_string(),
                },
                "Web search",
                Some(query),
            )
        }
        "collabAgentToolCall" => {
            let prompt = item.get("prompt").and_then(Value::as_str);
            named(
                ToolRole::Subagent {
                    description: prompt.map(first_line),
                },
                "Agent",
                prompt.map(first_line).as_deref(),
            )
        }
        "imageView" => ToolUse {
            locations: vec![text(item, "path").to_string()],
            ..named(ToolRole::Read, "View image", Some(text(item, "path")))
        },
        _ => return None,
    })
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

fn mcp_use(server: &str, tool: &str) -> ToolUse {
    let (server, action) = (humanize(server), humanize(tool));
    ToolUse {
        title: format!("{server}: {action}"),
        role: ToolRole::Mcp { server, action },
        detail: None,
        locations: Vec::new(),
    }
}

/// Codex has no read or search tool: it runs shell commands, and says what the ones it
/// recognises do. A command that is one read or one search shows as that; anything else is the
/// command itself.
fn command_use(command: &str, actions: Option<&Vec<Value>>) -> ToolUse {
    let inner = unwrap_shell(command);
    if let Some([action]) = actions.map(Vec::as_slice) {
        let path = action.get("path").and_then(Value::as_str);
        match text(action, "type") {
            "read" => {
                return ToolUse {
                    role: ToolRole::Read,
                    title: "Read".into(),
                    detail: path.map(str::to_string),
                    locations: path.map(str::to_string).into_iter().collect(),
                };
            }
            "search" => {
                let query = action.get("query").and_then(Value::as_str);
                return ToolUse {
                    role: ToolRole::Search,
                    title: "Search".into(),
                    detail: query.or(path).map(str::to_string),
                    locations: Vec::new(),
                };
            }
            "listFiles" => {
                return ToolUse {
                    role: ToolRole::Search,
                    title: "List files".into(),
                    detail: path.map(str::to_string),
                    locations: Vec::new(),
                };
            }
            _ => {}
        }
    }
    ToolUse {
        role: ToolRole::Command {
            command: inner.clone(),
            description: None,
        },
        title: inner,
        detail: None,
        locations: Vec::new(),
    }
}

/// Codex runs each command through a login shell (`/bin/zsh -lc '<command>'`); the thread shows
/// the command it wrote.
pub fn unwrap_shell(command: &str) -> String {
    let Some((shell, rest)) = command.split_once(' ') else {
        return command.to_string();
    };
    let is_shell = shell
        .rsplit('/')
        .next()
        .is_some_and(|name| matches!(name, "sh" | "bash" | "zsh"));
    let script = rest
        .strip_prefix("-lc ")
        .or_else(|| rest.strip_prefix("-c "));
    let (true, Some(script)) = (is_shell, script) else {
        return command.to_string();
    };
    let script = script.trim();
    let quoted = |quote: char| {
        (script.len() >= 2 && script.starts_with(quote) && script.ends_with(quote))
            .then(|| &script[1..script.len() - 1])
    };
    if let Some(inner) = quoted('\'') {
        inner.replace(r"'\''", "'")
    } else if let Some(inner) = quoted('"') {
        inner.replace(r#"\""#, "\"")
    } else {
        script.to_string()
    }
}

fn file_change_use(changes: Option<&Vec<Value>>) -> ToolUse {
    let changes = changes.map(Vec::as_slice).unwrap_or_default();
    let kind = changes
        .first()
        .and_then(|change| change.pointer("/kind/type"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (verb, title) = match kind {
        "add" => (EditVerb::Created, "Write"),
        "delete" => (EditVerb::Deleted, "Delete"),
        _ => (EditVerb::Edited, "Edit"),
    };
    let locations: Vec<String> = changes
        .iter()
        .map(|change| text(change, "path").to_string())
        .filter(|path| !path.is_empty())
        .collect();
    ToolUse {
        role: ToolRole::Edit { verb },
        title: title.into(),
        detail: locations.first().cloned(),
        locations,
    }
}

/// `item/started`: the step a tool call opens.
pub fn started(item: &Value, host_server: &str) -> Option<AgentEvent> {
    let tool = tool_use(item, host_server)?;
    Some(AgentEvent::ToolCall {
        id: text(item, "id").to_string(),
        title: tool.title,
        role: tool.role,
        status: ToolCallStatus::InProgress,
        locations: tool.locations,
        detail: tool.detail,
        hidden: false,
        parent_id: None,
    })
}

/// `item/completed`: how a tool call ended, and the end of what it printed.
pub fn completed(item: &Value, host_server: &str) -> Option<AgentEvent> {
    tool_use(item, host_server)?;
    let failed = match text(item, "status") {
        "failed" | "declined" | "interrupted" => true,
        _ => {
            item.get("exitCode")
                .and_then(Value::as_i64)
                .is_some_and(|code| code != 0)
                || item.get("success").and_then(Value::as_bool) == Some(false)
        }
    };
    let output = item
        .get("aggregatedOutput")
        .and_then(Value::as_str)
        .and_then(output_tail)
        .or_else(|| {
            item.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    Some(AgentEvent::ToolCallUpdate {
        id: text(item, "id").to_string(),
        title: None,
        status: Some(if failed {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        }),
        locations: Vec::new(),
        output,
    })
}

/// `turn/plan/updated`: Codex's plan, re-sent whole each time a step moves on.
pub fn plan(params: &Value) -> AgentEvent {
    let steps = params.get("plan").and_then(Value::as_array);
    AgentEvent::Plan {
        entries: steps
            .into_iter()
            .flatten()
            .map(|step| PlanStep {
                content: text(step, "step").to_string(),
                status: match text(step, "status") {
                    "inProgress" => PlanStepStatus::InProgress,
                    "completed" => PlanStepStatus::Completed,
                    _ => PlanStepStatus::Pending,
                },
            })
            .collect(),
    }
}

/// `thread/tokenUsage/updated`: the tokens the last model call left in context, and the window.
pub fn usage(params: &Value) -> Option<(u64, u64)> {
    let usage = params.get("tokenUsage")?;
    let used = usage.pointer("/last/totalTokens")?.as_u64()?;
    // 0 is "not reported": an unknown window shouldn't read as a full context.
    let window = usage
        .get("modelContextWindow")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some((used, window))
}

/// `thread/tokenUsage/updated`'s running total for the session, and the running total from
/// before the model call it reports, so a turn's spend is the first's `before` to the last's
/// `total` even on a resumed session. Codex counts cached input inside `inputTokens`.
pub fn spent(params: &Value) -> Option<(TurnTokens, TurnTokens)> {
    let usage = params.get("tokenUsage")?;
    let tokens = |at: &str| -> Option<TurnTokens> {
        let counts = usage.get(at)?;
        let count = |key: &str| counts.get(key).and_then(Value::as_u64).unwrap_or(0);
        let cached = count("cachedInputTokens");
        Some(TurnTokens {
            input: count("inputTokens").saturating_sub(cached),
            output: count("outputTokens"),
            cache_read: cached,
            cache_write: 0,
            reasoning: count("reasoningOutputTokens"),
        })
    };
    let total = tokens("total")?;
    let before = total.since(tokens("last").unwrap_or_default());
    Some((before, total))
}

/// How a `turn/completed` says its turn ended.
pub fn turn_end(turn: &Value) -> (StopReason, Option<String>) {
    match text(turn, "status") {
        "completed" => (StopReason::EndTurn, None),
        "interrupted" => (StopReason::failed(Some("interrupted".into())), None),
        _ => {
            let error = turn.get("error").filter(|error| !error.is_null());
            let message = error.map(|error| {
                let said = text(error, "message");
                match error.get("additionalDetails").and_then(Value::as_str) {
                    Some(details) if !details.is_empty() => format!("{said}\n{details}"),
                    _ => said.to_string(),
                }
            });
            (StopReason::failed(None), message)
        }
    }
}

/// The questions of an `item/tool/requestUserInput`, with the id Codex wants each answer under.
pub fn questions(params: &Value) -> Vec<(String, AgentQuestion)> {
    let asked = params.get("questions").and_then(Value::as_array);
    asked
        .into_iter()
        .flatten()
        .map(|question| {
            let options = question.get("options").and_then(Value::as_array);
            (
                text(question, "id").to_string(),
                AgentQuestion {
                    question: text(question, "question").to_string(),
                    header: text(question, "header").to_string(),
                    options: options
                        .into_iter()
                        .flatten()
                        .map(|option| QuestionOption {
                            label: text(option, "label").to_string(),
                            description: text(option, "description").to_string(),
                        })
                        .collect(),
                    multi_select: false,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_command_is_shown_as_the_agent_wrote_it() {
        for (wrapped, written) in [
            ("/bin/zsh -lc 'echo probe > b.txt'", "echo probe > b.txt"),
            (r#"/bin/bash -lc "git log --oneline""#, "git log --oneline"),
            (r"/bin/zsh -lc 'echo '\''hi'\'''", "echo 'hi'"),
            ("sh -c ls", "ls"),
            ("cargo test -c 'x'", "cargo test -c 'x'"),
            ("ls", "ls"),
        ] {
            assert_eq!(unwrap_shell(wrapped), written, "{wrapped}");
        }
    }

    #[test]
    fn a_command_that_only_reads_or_searches_shows_as_that() {
        let read = json!({
            "type": "commandExecution", "id": "c1", "command": "/bin/zsh -lc 'cat a.txt'",
            "commandActions": [{ "type": "read", "command": "cat a.txt", "name": "a.txt", "path": "/w/a.txt" }],
        });
        let tool = tool_use(&read, "cormux").unwrap();
        assert_eq!(tool.role, ToolRole::Read);
        assert_eq!(tool.locations, ["/w/a.txt"]);

        let search = json!({
            "type": "commandExecution", "id": "c2", "command": "/bin/zsh -lc 'rg todo src'",
            "commandActions": [{ "type": "search", "command": "rg todo src", "query": "todo", "path": "src" }],
        });
        let tool = tool_use(&search, "cormux").unwrap();
        assert_eq!(tool.role, ToolRole::Search);
        assert_eq!(tool.detail.as_deref(), Some("todo"));

        let piped = json!({
            "type": "commandExecution", "id": "c3", "command": "/bin/zsh -lc 'cat a.txt b.txt | wc -l'",
            "commandActions": [{ "type": "unknown", "command": "cat a.txt b.txt | wc -l" }],
        });
        let tool = tool_use(&piped, "cormux").unwrap();
        assert_eq!(
            tool.role,
            ToolRole::Command {
                command: "cat a.txt b.txt | wc -l".into(),
                description: None,
            }
        );
        assert_eq!(
            tool.asks_about().as_deref(),
            Some("cat a.txt b.txt | wc -l")
        );
        assert_eq!(tool.name(), "Shell");
    }

    #[test]
    fn a_file_change_names_its_files_and_what_it_did_to_the_first() {
        let item = json!({
            "type": "fileChange", "id": "f1", "status": "inProgress",
            "changes": [
                { "path": "/w/new.rs", "kind": { "type": "add" }, "diff": "" },
                { "path": "/w/old.rs", "kind": { "type": "update", "move_path": null }, "diff": "" },
            ],
        });
        let tool = tool_use(&item, "cormux").unwrap();
        assert_eq!(
            tool.role,
            ToolRole::Edit {
                verb: EditVerb::Created
            }
        );
        assert_eq!(tool.locations, ["/w/new.rs", "/w/old.rs"]);
        assert_eq!(tool.asks_about().as_deref(), Some("/w/new.rs"));
    }

    #[test]
    fn the_hosts_tools_show_under_the_hosts_server() {
        let item = json!({ "type": "dynamicToolCall", "id": "d1", "tool": "create_thread" });
        assert_eq!(
            tool_use(&item, "cormux").unwrap().role,
            ToolRole::Mcp {
                server: "Cormux".into(),
                action: "Create thread".into(),
            }
        );
        assert!(tool_use(&json!({ "type": "agentMessage", "id": "m" }), "cormux").is_none());
    }

    #[test]
    fn a_finished_command_says_whether_it_failed_and_what_it_printed() {
        let item = |exit: i64, status: &str| {
            json!({
                "type": "commandExecution", "id": "c1", "command": "ls", "status": status,
                "exitCode": exit, "aggregatedOutput": "a.txt\n",
            })
        };
        for (exit, status, expected) in [
            (0, "completed", ToolCallStatus::Completed),
            (1, "completed", ToolCallStatus::Failed),
            (0, "declined", ToolCallStatus::Failed),
        ] {
            let Some(AgentEvent::ToolCallUpdate { status, output, .. }) =
                completed(&item(exit, status), "cormux")
            else {
                panic!("a command's end updates its step");
            };
            assert_eq!(status, Some(expected));
            assert_eq!(output.as_deref(), Some("a.txt"));
        }
    }

    #[test]
    fn a_turn_ends_as_its_status_says() {
        assert_eq!(
            turn_end(&json!({ "status": "completed", "error": null })),
            (StopReason::EndTurn, None)
        );
        assert_eq!(
            turn_end(&json!({ "status": "interrupted" })).0,
            StopReason::Failed("interrupted".into())
        );
        let (reason, error) = turn_end(&json!({
            "status": "failed",
            "error": { "message": "You've hit your usage limit.", "additionalDetails": null },
        }));
        assert_eq!(reason, StopReason::Failed("error".into()));
        assert_eq!(error.as_deref(), Some("You've hit your usage limit."));
    }

    #[test]
    fn usage_is_what_the_last_call_left_in_context() {
        let params = json!({ "tokenUsage": {
            "total": { "totalTokens": 30000 },
            "last": { "totalTokens": 12003 },
            "modelContextWindow": 258400,
        }});
        assert_eq!(usage(&params), Some((12003, 258400)));
        assert_eq!(usage(&json!({})), None);
    }

    #[test]
    fn a_token_update_gives_the_running_total_before_and_after_its_call() {
        let params = json!({ "tokenUsage": {
            "total": { "inputTokens": 900, "cachedInputTokens": 600, "outputTokens": 120,
                       "reasoningOutputTokens": 40, "totalTokens": 1020 },
            "last": { "inputTokens": 300, "cachedInputTokens": 200, "outputTokens": 20,
                      "reasoningOutputTokens": 5, "totalTokens": 320 },
        }});
        let (before, total) = spent(&params).unwrap();
        assert_eq!(
            total,
            TurnTokens {
                input: 300,
                output: 120,
                cache_read: 600,
                cache_write: 0,
                reasoning: 40
            }
        );
        assert_eq!(
            total.since(before),
            TurnTokens {
                input: 100,
                output: 20,
                cache_read: 200,
                cache_write: 0,
                reasoning: 5
            }
        );
        assert_eq!(spent(&json!({})), None);
    }
}
