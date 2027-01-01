//! What Settings › Usage asks of the log.

use std::path::PathBuf;

use tauri::State;

use crate::error::Result;
use crate::state::AppState;

use super::UsageSummary;
use super::dashboard::{UsageDashboard, UsageRange};

#[tauri::command]
#[specta::specta]
pub async fn usage_summary(state: State<'_, AppState>) -> Result<UsageSummary> {
    state.store.blocking(|store| store.usage_summary()).await
}

/// The Usage page's numbers for `range`, its days split at local midnight in a time zone
/// `utc_offset_minutes` ahead of UTC.
#[tauri::command]
#[specta::specta]
pub async fn usage_dashboard(
    range: UsageRange,
    utc_offset_minutes: i32,
    state: State<'_, AppState>,
) -> Result<UsageDashboard> {
    let mut dashboard = state
        .store
        .blocking(move |store| {
            store.usage_dashboard(range, utc_offset_minutes, crate::time::unix_ms())
        })
        .await?;
    dashboard.totals.focused_ms += super::session::focused_so_far() as f64;
    Ok(dashboard)
}

/// Writes the log to `path` as JSON Lines, from `since_ms` on when given. Returns how many events
/// it wrote.
#[tauri::command]
#[specta::specta]
pub async fn export_usage(
    path: String,
    since_ms: Option<f64>,
    state: State<'_, AppState>,
) -> Result<u32> {
    let path = PathBuf::from(path);
    let since_ms = since_ms.map(|ms| ms as i64);
    let written = state
        .store
        .blocking(move |store| super::export_to(store, &path, since_ms))
        .await?;
    Ok(u32::try_from(written).unwrap_or(u32::MAX))
}
