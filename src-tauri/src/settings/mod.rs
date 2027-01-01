//! The user's app-wide preferences: one typed struct, stored one row per field in the settings
//! table under the field's wire name, so its `settings!` list is the only list of keys, for the
//! struct and its patch alike (and, through its `Default`, of defaults: the webview gets them as
//! `DEFAULT_SETTINGS`).

pub mod commands;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::engines::EngineKind;
use crate::error::{Error, Result};
use crate::store::Store;

pub const DEFAULT_WORKTREE_ROOT: &str = "~/.harness/worktrees";

/// Declares `Settings` and `SettingsPatch` from one field list: a patch names any of the fields,
/// and nothing else.
macro_rules! settings {
    ($($(#[doc = $doc:literal])* $field:ident: $ty:ident $(<$item:ident>)?,)*) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
        #[serde(rename_all = "camelCase")]
        pub struct Settings {
            $($(#[doc = $doc])* pub $field: $ty $(<$item>)?,)*
        }

        #[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
        #[serde(rename_all = "camelCase", default, deny_unknown_fields)]
        pub struct SettingsPatch {
            $($(#[doc = $doc])* #[specta(optional)] pub $field: Option<$ty $(<$item>)?>,)*
        }
    };
}

settings! {
    reduce_motion: bool,
    /// Approve every tool request without asking. Questions still wait for the user.
    run_everything: bool,
    notify_approvals: bool,
    default_engine: EngineKind,
    /// Where ⌘↵ in a thread's prompt goes once the message is sent.
    send_and_next: SendAndNext,
    /// Preferred repo id for new threads; it may have been removed since.
    default_repo: String,
    /// The folder new worktrees go in, as the user typed it (`~` allowed). Blank saves the
    /// default folder.
    worktree_root: String,
    /// The app Open in Terminal launches; empty means Terminal.
    terminal_app: String,
    /// The app Open in Editor launches; empty means Zed.
    editor_app: String,
    /// The runner a phone connects to over Tailscale.
    remote_enabled: bool,
    /// The port the runner listens on.
    remote_port: u16,
    /// Keep the Mac from idle-sleeping while the runner is on.
    remote_keep_awake: bool,
    /// On battery, the percentage below which the Mac is no longer kept awake.
    remote_battery_floor: u8,
}

/// The thread ⌘↵ moves on to after sending. Snoozed threads are never picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SendAndNext {
    /// The unread thread that moved most recently.
    NewestUnread,
    /// The thread that has waited on you longest, the top of the sidebar.
    Oldest,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            run_everything: false,
            notify_approvals: true,
            default_engine: EngineKind::Claude,
            send_and_next: SendAndNext::NewestUnread,
            default_repo: String::new(),
            worktree_root: DEFAULT_WORKTREE_ROOT.into(),
            terminal_app: String::new(),
            editor_app: String::new(),
            remote_enabled: false,
            remote_port: crate::remote::DEFAULT_PORT,
            remote_keep_awake: true,
            remote_battery_floor: 30,
        }
    }
}

/// The settings as last read, which every permission request, snapshot, tool call and runner
/// tick asks for. The store drops it whenever it writes a setting, and a read that raced a write
/// isn't kept, so nothing reads a value older than the last write.
#[derive(Default)]
pub struct SettingsCache {
    /// Moves on every write, after it commits.
    generation: AtomicU64,
    read: Mutex<Option<Arc<Settings>>>,
    #[cfg(test)]
    reads: std::sync::atomic::AtomicUsize,
}

impl SettingsCache {
    /// Called by the store after each write to the settings table has committed.
    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *crate::sync::lock(&self.read) = None;
    }

    fn get(&self, read: impl FnOnce() -> Result<Settings>) -> Result<Arc<Settings>> {
        if let Some(settings) = crate::sync::lock(&self.read).as_ref() {
            return Ok(settings.clone());
        }
        let generation = self.generation.load(Ordering::SeqCst);
        #[cfg(test)]
        self.reads.fetch_add(1, Ordering::SeqCst);
        let settings = Arc::new(read()?);
        let mut cached = crate::sync::lock(&self.read);
        // A write that landed meanwhile may not be in what was read.
        if self.generation.load(Ordering::SeqCst) == generation {
            *cached = Some(settings.clone());
        }
        Ok(settings)
    }
}

impl Settings {
    /// A store that can't be read at all gives the defaults, which ask before running anything.
    pub fn load(store: &Store) -> Self {
        Self::shared(store).as_ref().clone()
    }

    /// `load`, without copying the settings out of the cache.
    pub fn shared(store: &Store) -> Arc<Self> {
        store
            .settings_cache()
            .get(|| Self::read_stored(store))
            .unwrap_or_else(|error| {
                log::warn!("reading settings: {error}");
                Arc::new(Self::default())
            })
    }

    /// What's stored, with anything missing or unreadable at its default.
    pub fn read(store: &Store) -> Result<Self> {
        Ok(store
            .settings_cache()
            .get(|| Self::read_stored(store))?
            .as_ref()
            .clone())
    }

    fn read_stored(store: &Store) -> Result<Self> {
        let rows = store.with_read(crate::store::settings_in)?;
        Ok(Self::from_rows(rows.into_iter().collect()))
    }

    /// Each stored row over the defaults, field by field: a row that doesn't read as its
    /// field's type (a word no engine has, `maybe` for a flag) leaves the default.
    fn from_rows(rows: HashMap<String, String>) -> Self {
        let defaults = Self::default();
        let mut fields = match serde_json::to_value(&defaults) {
            Ok(Value::Object(fields)) => fields,
            _ => return defaults,
        };
        let keys: Vec<String> = fields.keys().cloned().collect();
        for key in keys {
            let Some(stored) = rows
                .get(&key)
                .and_then(|raw| stored_value(&fields[&key], raw))
            else {
                continue;
            };
            let default = fields.insert(key.clone(), stored);
            if serde_json::from_value::<Self>(Value::Object(fields.clone())).is_err()
                && let Some(default) = default
            {
                fields.insert(key, default);
            }
        }
        serde_json::from_value(Value::Object(fields)).unwrap_or(defaults)
    }

    /// Saves what `patch` changes, all or nothing.
    pub fn update(store: &Store, mut patch: SettingsPatch) -> Result<()> {
        for path in [
            &mut patch.worktree_root,
            &mut patch.terminal_app,
            &mut patch.editor_app,
        ]
        .into_iter()
        .flatten()
        {
            *path = path.trim().to_string();
        }
        if patch
            .remote_port
            .is_some_and(|port| port < crate::remote::MIN_PORT)
        {
            return Err(Error::Invalid(format!(
                "Pick a port from {} up.",
                crate::remote::MIN_PORT
            )));
        }
        if let Some(floor) = &mut patch.remote_battery_floor {
            *floor = (*floor).clamp(crate::power::MIN_FLOOR, crate::power::MAX_FLOOR);
        }
        let fields = match serde_json::to_value(&patch) {
            Ok(Value::Object(fields)) => fields,
            _ => return Ok(()),
        };
        let rows: Vec<(String, String)> = fields
            .into_iter()
            .filter(|(_, value)| !value.is_null())
            .map(|(key, value)| (key, stored_text(value)))
            .collect();
        let rows: Vec<(&str, String)> = rows
            .iter()
            .map(|(key, text)| (key.as_str(), text.clone()))
            .collect();
        store.set_settings(&rows)
    }

    /// `engine`, or the one the user's settings start new threads on when none was picked.
    pub fn engine_or_default(store: &Store, engine: Option<EngineKind>) -> EngineKind {
        engine.unwrap_or_else(|| Self::load(store).default_engine())
    }

    pub fn default_engine(&self) -> EngineKind {
        self.default_engine
    }

    #[cfg(test)]
    pub fn save(&self, store: &Store) {
        let patch = serde_json::from_value(serde_json::to_value(self).unwrap()).unwrap();
        Self::update(store, patch).unwrap();
    }
}

fn stored_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// A blank string reads as the default, which is how "back to the default folder" is saved.
fn stored_value(default: &Value, raw: &str) -> Option<Value> {
    match default {
        Value::Bool(_) => match raw.trim() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        Value::String(_) => (!raw.trim().is_empty()).then(|| Value::String(raw.to_string())),
        _ => serde_json::from_str(raw).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bug: every load read the table and deserialized the struct once per stored field, on
    /// every permission request, snapshot, tool call and runner tick.
    #[test]
    fn settings_are_read_once_until_one_is_written() {
        let store = Store::in_memory().unwrap();
        let reads = || store.settings_cache().reads.load(Ordering::SeqCst);
        Settings::load(&store);
        Settings::load(&store);
        Settings::read(&store).unwrap();
        assert_eq!(reads(), 1);

        Settings::update(
            &store,
            SettingsPatch {
                run_everything: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(Settings::load(&store).run_everything);
        assert_eq!(reads(), 2);

        store.set_setting("editorApp", "Cursor").unwrap();
        assert_eq!(Settings::shared(&store).editor_app, "Cursor");
        assert_eq!(reads(), 3);
        Settings::load(&store);
        assert_eq!(reads(), 3);
    }

    /// `cargo test --release --lib settings_timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn settings_timing() {
        use std::time::Instant;
        let store = Store::in_memory().unwrap();
        Settings {
            run_everything: true,
            ..Settings::default()
        }
        .save(&store);
        const N: u32 = 10_000;
        let start = Instant::now();
        for _ in 0..N {
            std::hint::black_box(Settings::read_stored(&store).unwrap());
        }
        let uncached = start.elapsed();
        let start = Instant::now();
        for _ in 0..N {
            std::hint::black_box(Settings::load(&store));
        }
        let cached = start.elapsed();
        eprintln!(
            "settings load: {:.2} us read from the table, {:.2} us cached",
            uncached.as_secs_f64() * 1e6 / f64::from(N),
            cached.as_secs_f64() * 1e6 / f64::from(N)
        );
    }

    #[test]
    fn a_read_that_raced_a_write_is_not_kept() {
        let cache = SettingsCache::default();
        let raced = cache
            .get(|| {
                cache.invalidate();
                Ok(Settings::default())
            })
            .unwrap();
        assert_eq!(*raced, Settings::default());
        assert!(crate::sync::lock(&cache.read).is_none());
    }

    #[test]
    fn nothing_stored_reads_as_the_defaults() {
        let store = Store::in_memory().unwrap();
        assert_eq!(Settings::load(&store), Settings::default());
    }

    #[test]
    fn the_runner_port_and_battery_floor_are_kept_in_range() {
        let store = Store::in_memory().unwrap();
        let low = Settings::update(
            &store,
            SettingsPatch {
                remote_port: Some(80),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(low, Error::Invalid(_)), "{low}");
        Settings::update(
            &store,
            SettingsPatch {
                remote_battery_floor: Some(100),
                ..Default::default()
            },
        )
        .unwrap();
        let settings = Settings::load(&store);
        assert_eq!(settings.remote_port, crate::remote::DEFAULT_PORT);
        assert_eq!(settings.remote_battery_floor, crate::power::MAX_FLOOR);
    }

    #[test]
    fn an_update_changes_only_what_it_names() {
        let store = Store::in_memory().unwrap();
        Settings::update(
            &store,
            SettingsPatch {
                reduce_motion: Some(true),
                notify_approvals: Some(false),
                worktree_root: Some("  ~/trees ".into()),
                ..Default::default()
            },
        )
        .unwrap();
        Settings::update(
            &store,
            SettingsPatch {
                worktree_root: Some(String::new()),
                ..Default::default()
            },
        )
        .unwrap();

        let settings = Settings::load(&store);
        assert!(settings.reduce_motion);
        assert!(!settings.notify_approvals);
        assert_eq!(settings.worktree_root, DEFAULT_WORKTREE_ROOT);
        assert_eq!(settings.default_engine(), EngineKind::Claude);
    }

    #[test]
    fn rows_are_stored_under_the_wire_names_in_the_form_older_builds_wrote() {
        let store = Store::in_memory().unwrap();
        let settings = Settings {
            run_everything: true,
            terminal_app: " iTerm ".into(),
            ..Settings::default()
        };
        settings.save(&store);
        let rows: HashMap<_, _> = store
            .with_read(crate::store::settings_in)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(rows["runEverything"], "true");
        assert_eq!(rows["defaultEngine"], "claude");
        assert_eq!(rows["terminalApp"], "iTerm");
        assert_eq!(
            Settings::load(&store),
            Settings {
                terminal_app: "iTerm".into(),
                ..settings
            }
        );
    }

    #[test]
    fn every_field_saves_and_reads_back() {
        let store = Store::in_memory().unwrap();
        let settings = Settings {
            reduce_motion: true,
            run_everything: true,
            notify_approvals: false,
            default_engine: EngineKind::Claude,
            send_and_next: SendAndNext::Oldest,
            default_repo: "r1".into(),
            worktree_root: "~/trees".into(),
            terminal_app: "iTerm".into(),
            editor_app: "Cursor".into(),
            remote_enabled: true,
            remote_port: 5151,
            remote_keep_awake: false,
            remote_battery_floor: 45,
        };
        settings.save(&store);
        assert_eq!(Settings::load(&store), settings);
    }

    #[test]
    fn a_patch_naming_no_setting_is_refused() {
        let patch = serde_json::from_value::<SettingsPatch>(
            serde_json::json!({ "reduceMotion": true, "colour": "red" }),
        );
        assert!(patch.is_err());
    }

    #[test]
    fn rows_that_dont_read_leave_the_default() {
        let rows = |pairs: &[(&str, &str)]| {
            Settings::from_rows(
                pairs
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            )
        };
        let settings = rows(&[("defaultEngine", "claude"), ("runEverything", "true")]);
        assert!(settings.run_everything);
        assert_eq!(settings.default_engine, EngineKind::Claude);
        let settings = rows(&[("defaultEngine", "cursor"), ("notifyApprovals", "maybe")]);
        assert_eq!(settings.default_engine, EngineKind::Claude);
        assert!(settings.notify_approvals);
    }
}
