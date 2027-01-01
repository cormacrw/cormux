//! A tool call as the thread shows it, whichever engine made it.

use serde_json::Value;

use super::events::ToolRole;
use super::words::humanize;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub role: ToolRole,
    /// The command for a shell call, otherwise the tool as words.
    pub title: String,
    pub detail: Option<String>,
    pub locations: Vec<String>,
}

impl ToolUse {
    /// A call to an MCP server's tool, both named as words.
    pub fn mcp(server: &str, tool: &str) -> Self {
        let (server, action) = (humanize(server), humanize(tool));
        Self {
            title: format!("{server}: {action}"),
            role: ToolRole::Mcp { server, action },
            detail: None,
            locations: Vec::new(),
        }
    }

    /// What a permission request names: the command a shell call would run, or the file a tool
    /// would touch.
    pub fn asks_about(&self) -> Option<String> {
        match &self.role {
            ToolRole::Command { command, .. } => (!command.is_empty()).then(|| command.clone()),
            // An MCP tool that runs a command (the host's `watch`) names it, as a shell call does.
            ToolRole::Mcp { .. } if self.locations.is_empty() => self.detail.clone(),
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

/// A string field of a JSON object, empty when it's missing or isn't a string.
pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}
