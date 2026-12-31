use serde::{Deserialize, Serialize};
use specta::Type;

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
    pub fn claude() -> Self {
        Self {
            models: static_models(),
            efforts: static_efforts(),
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
const CLAUDE_MODELS: [(&str, &str, &str); 4] = [
    ("fable", "claude-fable-5-2", "Fable 5.2"),
    ("opus", "claude-opus-5-6", "Opus 5.6"),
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

/// The newest version of each model family, in the order listed: `gpt-6.3-astra` stays and
/// `gpt-6.2-astra` goes. An id's numbers are its version and the rest is its family.
pub fn newest_versions(models: Vec<ModelOption>) -> Vec<ModelOption> {
    fn parts(id: &str) -> (String, Vec<u32>) {
        let (mut family, mut version) = (Vec::new(), Vec::new());
        for word in id.split('-') {
            let numbers: Option<Vec<u32>> = word.split('.').map(|n| n.parse().ok()).collect();
            match numbers {
                Some(numbers) => version.extend(numbers),
                None => family.push(word),
            }
        }
        (family.join("-"), version)
    }
    let mut newest: std::collections::HashMap<String, Vec<u32>> = Default::default();
    for model in &models {
        let (family, version) = parts(&model.id);
        let known = newest.entry(family).or_default();
        if version > *known {
            *known = version;
        }
    }
    models
        .into_iter()
        .filter(|model| {
            let (family, version) = parts(&model.id);
            newest.get(&family) == Some(&version)
        })
        .collect()
}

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

    fn ids(models: &[ModelOption]) -> Vec<&str> {
        models.iter().map(|model| model.id.as_str()).collect()
    }

    #[test]
    fn only_the_newest_version_of_each_family_is_offered() {
        let listed = options(&[
            ("gpt-6.3-astra", ""),
            ("gpt-6.2-astra", ""),
            ("gpt-6.2-sol", ""),
            ("gpt-6.1-sol", ""),
            ("gpt-6-luna", ""),
            ("gpt-5.6-luna", ""),
            ("gemini-4-neon", ""),
            ("claude-opus-5-5", ""),
            ("claude-opus-5-10", ""),
        ]);
        assert_eq!(
            ids(&newest_versions(listed)),
            [
                "gpt-6.3-astra",
                "gpt-6.2-sol",
                "gpt-6-luna",
                "gemini-4-neon",
                "claude-opus-5-10"
            ]
        );
    }

    #[test]
    fn a_thread_starts_on_the_last_model_picked_while_it_is_offered_else_the_newest() {
        let claude = EngineOptions::claude();
        assert_eq!(claude.model(None).as_deref(), Some("claude-fable-5-2"));
        assert_eq!(
            claude.model(Some("claude-opus-5-6")).as_deref(),
            Some("claude-opus-5-6")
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
