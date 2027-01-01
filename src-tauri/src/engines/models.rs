use serde::{Deserialize, Serialize};
use specta::Type;

use super::events::EngineKind;

/// One entry in the composer's model or effort picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// What the engine is told: for Claude, a `--model` alias or `--effort` level.
    pub id: String,
    pub label: String,
}

/// The models or effort levels a thread can switch to, and the one it's on. A model is always
/// named; `None` for an effort is the engine's default, which only threads from before efforts
/// started on medium are left on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadModels {
    pub current: Option<String>,
    pub options: Vec<ModelOption>,
}

/// What a thread on one engine can pick from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineOptions {
    pub models: Vec<ModelOption>,
    /// Empty when the engine has no effort levels to pick.
    pub efforts: Vec<ModelOption>,
}

impl EngineOptions {
    /// What a thread on `engine` can pick from. A fixed list, so the pickers open at once
    /// rather than waiting on the CLI to list its models.
    pub fn of(engine: EngineKind) -> Self {
        match engine {
            EngineKind::Claude => Self {
                models: static_models(),
                efforts: static_efforts(),
            },
            EngineKind::Codex => Self {
                models: options(&CODEX_MODELS),
                efforts: static_efforts(),
            },
            EngineKind::Antigravity => Self {
                models: options(&ANTIGRAVITY_MODELS),
                efforts: super::antigravity::efforts(),
            },
        }
    }
}

impl EngineOptions {
    /// The model a thread starts on when none was picked for it: the one last picked for the
    /// engine if it's still offered, else the first listed, which is the engine's newest.
    pub fn model(&self, last_picked: Option<&str>) -> Option<String> {
        let offered = |id: &&str| self.models.iter().any(|model| model.id == *id);
        last_picked
            .filter(offered)
            .or(self.models.first().map(|model| model.id.as_str()))
            .map(str::to_string)
    }
}

/// Claude Code's newest model of each family, strongest first, by the full id `--model` takes
/// so the label's version is the one that runs. Bump both when a family gets a new version.
/// Opus 5.5 stays listed beside Opus 5.6 while the two are trialled; a family alias reads as
/// the first entry that has it, so `opus` is still 5.6.
const CLAUDE_MODELS: [(&str, &str, &str); 5] = [
    ("fable", "claude-fable-5-2", "Fable 5.2"),
    ("opus", "claude-opus-5-6", "Opus 5.6"),
    ("opus", "claude-opus-5-5", "Opus 5.5"),
    ("sonnet", "claude-sonnet-5-5", "Sonnet 5.5"),
    ("haiku", "claude-haiku-5-5", "Haiku 5.5"),
];

pub fn static_models() -> Vec<ModelOption> {
    CLAUDE_MODELS
        .iter()
        .map(|(_, id, label)| ModelOption {
            id: (*id).into(),
            label: (*label).into(),
        })
        .collect()
}

/// A stored model as the id it's listed under: threads from before models were named by
/// version hold Claude Code's family aliases.
pub fn named(model: &str) -> &str {
    CLAUDE_MODELS
        .iter()
        .find(|(alias, _, _)| *alias == model)
        .map_or(model, |(_, id, _)| id)
}

/// Codex's newest model of each family, its default first, as `model/list` names them. Bump
/// one when its family gets a new version.
const CODEX_MODELS: [(&str, &str); 4] = [
    ("gpt-6.3-astra", "GPT-6.3-Astra"),
    ("gpt-6.2-sol", "GPT-6.2-Sol"),
    ("gpt-6.1-terra", "GPT-6.1 Terra"),
    ("gpt-6-luna", "GPT-6-Luna"),
];

/// The models `agy models` lists, each once without its thinking level, which is picked
/// apart. Bump one when Antigravity offers a new version.
const ANTIGRAVITY_MODELS: [(&str, &str); 8] = [
    ("gemini-4-neon", "Gemini Neon"),
    ("gemini-4-carbon", "Gemini Carbon"),
    ("gemini-helium", "Gemini Helium"),
    ("gemini-4-hydrogen", "Gemini Hydrogen"),
    ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
    ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
];

/// The effort a thread starts on when none is picked. Every engine's levels include it.
pub const DEFAULT_EFFORT: &str = "medium";

/// Claude Code's `--effort` levels, which Codex takes too. Claude settles a level a model can't
/// do on the nearest it can.
pub fn static_efforts() -> Vec<ModelOption> {
    options(&[
        ("low", "Low"),
        ("medium", "Medium"),
        ("high", "High"),
        ("xhigh", "Extra high"),
        ("max", "Max"),
    ])
}

pub(super) fn options(pairs: &[(&str, &str)]) -> Vec<ModelOption> {
    pairs
        .iter()
        .map(|(id, label)| ModelOption {
            id: (*id).into(),
            label: (*label).into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_offers_models_and_efforts() {
        for engine in EngineKind::ALL {
            let options = EngineOptions::of(engine);
            assert!(!options.models.is_empty(), "{engine:?} offers no models");
            assert!(!options.efforts.is_empty(), "{engine:?} offers no efforts");
        }
    }

    #[test]
    fn a_thread_starts_on_the_last_model_picked_while_it_is_offered_else_the_newest() {
        let claude = EngineOptions::of(EngineKind::Claude);
        assert_eq!(claude.model(None).as_deref(), Some("claude-fable-5-2"));
        assert_eq!(
            claude.model(Some("claude-opus-5-6")).as_deref(),
            Some("claude-opus-5-6")
        );
        assert_eq!(
            claude.model(Some("claude-opus-5-5")).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            claude.model(Some("claude-opus-4")).as_deref(),
            Some("claude-fable-5-2")
        );
        assert_eq!(EngineOptions::default().model(Some("x")), None);
    }

    #[test]
    fn a_family_alias_reads_as_the_version_it_is_listed_under() {
        assert_eq!(named("opus"), "claude-opus-5-6");
        assert_eq!(named("gpt-6.3-astra"), "gpt-6.3-astra");
    }
}
