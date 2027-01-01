//! The Usage page's numbers, added up from the log in Rust so the webview gets totals and a few
//! short lists, never the events themselves.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use crate::error::Result;
use crate::store::Store;

const DAY_MS: i64 = 86_400_000;

/// How many repos the page lists, busiest first.
const TOP_REPOS: usize = 6;

/// How far back the page looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum UsageRange {
    Week,
    Month,
    Quarter,
    All,
}

impl UsageRange {
    fn days(self) -> Option<i64> {
        match self {
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::Quarter => Some(90),
            Self::All => None,
        }
    }
}

/// Everything the Usage page shows for one range.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboard {
    pub totals: UsageTotals,
    /// Every day of the range, oldest first, days with nothing included. Empty when the log is.
    pub days: Vec<UsageDay>,
    /// By turns, most first.
    pub models: Vec<UsageSlice>,
    pub engines: Vec<UsageSlice>,
    /// Turns by effort; `default` for a thread that didn't pick one.
    pub efforts: Vec<UsageSlice>,
    /// Tool calls by kind, `count` being calls.
    pub tools: Vec<UsageSlice>,
    pub outcomes: Vec<UsageSlice>,
    /// The busiest few, by turns.
    pub repos: Vec<UsageSlice>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub turns: u32,
    pub threads: u32,
    /// Input and output, without cache reads or writes.
    pub tokens: f64,
    pub cache_tokens: f64,
    pub cost_usd: f64,
    /// Time agents spent on turns, added up across threads.
    pub agent_ms: f64,
    /// Time Cormux's window had focus, this session's so far included.
    pub focused_ms: f64,
    pub pull_requests: u32,
    pub approvals: u32,
    pub median_approval_wait_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageDay {
    /// The day's local midnight, in Unix milliseconds.
    pub day_ms: f64,
    pub turns: u32,
    pub tokens: f64,
    pub cost_usd: f64,
}

/// One row of a split: a model, an engine, a tool kind.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageSlice {
    pub name: String,
    pub count: u32,
    pub tokens: f64,
}

/// What the page reads of a `turn_ended` row; anything else in it is left alone.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Turn {
    engine: String,
    model: Option<String>,
    effort: Option<String>,
    repo: Option<String>,
    outcome: String,
    duration_ms: u64,
    tokens: Option<Tokens>,
    cost_usd: Option<f64>,
    tool_calls: BTreeMap<String, u32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Tokens {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

/// Counts and tokens by name, for one split.
#[derive(Default)]
struct Split(HashMap<String, (u32, f64)>);

impl Split {
    fn add(&mut self, name: &str, count: u32, tokens: f64) {
        let entry = self.0.entry(name.to_string()).or_default();
        entry.0 += count;
        entry.1 += tokens;
    }

    /// Most first, by count then tokens, ties by name so the order is stable.
    fn ranked(self) -> Vec<UsageSlice> {
        let mut slices: Vec<UsageSlice> = self
            .0
            .into_iter()
            .map(|(name, (count, tokens))| UsageSlice {
                name,
                count,
                tokens,
            })
            .collect();
        slices.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then(b.tokens.total_cmp(&a.tokens))
                .then_with(|| a.name.cmp(&b.name))
        });
        slices
    }
}

/// The local day `at_ms` falls on, as days since the epoch.
fn local_day(at_ms: i64, offset_ms: i64) -> i64 {
    (at_ms + offset_ms).div_euclid(DAY_MS)
}

fn median(mut values: Vec<u64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) as f64 / 2.0
    } else {
        values[mid] as f64
    })
}

impl Store {
    /// Adds up the log for `range` ending today, in a time zone `utc_offset_minutes` ahead of UTC.
    pub fn usage_dashboard(
        &self,
        range: UsageRange,
        utc_offset_minutes: i32,
        now_ms: i64,
    ) -> Result<UsageDashboard> {
        let offset_ms = i64::from(utc_offset_minutes) * 60_000;
        let today = local_day(now_ms, offset_ms);
        let first_day = range.days().map(|days| today - (days - 1));
        let since_ms = first_day.map_or(i64::MIN, |day| day * DAY_MS - offset_ms);

        let rows: Vec<(i64, String, String)> = self.with_read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT at_ms, kind, data FROM usage_events
                 WHERE at_ms >= ?1 AND kind IN
                    ('turn_ended', 'thread_created', 'app_quit', 'pull_request_created',
                     'approval_answered')
                 ORDER BY at_ms",
            )?;
            let rows = stmt.query_map([since_ms], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })?;

        let mut totals = UsageTotals::default();
        let mut days: BTreeMap<i64, UsageDay> = BTreeMap::new();
        let (mut models, mut engines, mut efforts) =
            (Split::default(), Split::default(), Split::default());
        let (mut tools, mut outcomes, mut repos) =
            (Split::default(), Split::default(), Split::default());
        let mut waits = Vec::new();
        let mut oldest_day = None;

        for (at_ms, kind, data) in rows {
            let day = local_day(at_ms, offset_ms);
            oldest_day.get_or_insert(day);
            match kind.as_str() {
                "turn_ended" => {
                    let Ok(turn) = serde_json::from_str::<Turn>(&data) else {
                        continue;
                    };
                    let tokens = turn.tokens.unwrap_or_default();
                    let used = (tokens.input + tokens.output) as f64;
                    let cost = turn.cost_usd.unwrap_or(0.0);
                    totals.turns += 1;
                    totals.tokens += used;
                    totals.cache_tokens += (tokens.cache_read + tokens.cache_write) as f64;
                    totals.cost_usd += cost;
                    totals.agent_ms += turn.duration_ms as f64;
                    let entry = days.entry(day).or_default();
                    entry.turns += 1;
                    entry.tokens += used;
                    entry.cost_usd += cost;
                    models.add(turn.model.as_deref().unwrap_or("unknown"), 1, used);
                    engines.add(&turn.engine, 1, used);
                    efforts.add(turn.effort.as_deref().unwrap_or("default"), 1, used);
                    outcomes.add(&turn.outcome, 1, used);
                    if let Some(repo) = &turn.repo {
                        repos.add(repo, 1, used);
                    }
                    for (tool, calls) in &turn.tool_calls {
                        tools.add(tool, *calls, 0.0);
                    }
                }
                "thread_created" => totals.threads += 1,
                "pull_request_created" => totals.pull_requests += 1,
                "app_quit" => {
                    let focused = serde_json::from_str::<serde_json::Value>(&data)
                        .ok()
                        .and_then(|value| value["focused_ms"].as_u64())
                        .unwrap_or(0);
                    totals.focused_ms += focused as f64;
                }
                "approval_answered" => {
                    totals.approvals += 1;
                    if let Some(wait) = serde_json::from_str::<serde_json::Value>(&data)
                        .ok()
                        .and_then(|value| value["wait_ms"].as_u64())
                    {
                        waits.push(wait);
                    }
                }
                _ => {}
            }
        }
        totals.median_approval_wait_ms = median(waits);

        // A fixed range shows all its days; "all" starts at the first thing recorded.
        let days = match first_day.or(oldest_day) {
            Some(first) => (first..=today.max(first))
                .map(|day| UsageDay {
                    day_ms: (day * DAY_MS - offset_ms) as f64,
                    ..days.remove(&day).unwrap_or_default()
                })
                .collect(),
            None => Vec::new(),
        };

        let mut repos = repos.ranked();
        repos.truncate(TOP_REPOS);
        Ok(UsageDashboard {
            totals,
            days,
            models: models.ranked(),
            engines: engines.ranked(),
            efforts: efforts.ranked(),
            tools: tools.ranked(),
            outcomes: outcomes.ranked(),
            repos,
        })
    }
}

#[cfg(test)]
#[path = "dashboard_tests.rs"]
mod tests;
