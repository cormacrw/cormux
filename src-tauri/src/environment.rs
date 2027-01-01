//! The login-shell environment the app runs git, `gh` and agents in, and what it finds there.

use tauri::State;

use crate::engines::{EngineKind, EngineStatus};
use crate::error::Result;
use crate::state::AppState;

#[tauri::command]
#[specta::specta]
pub async fn reload_environment(state: State<'_, AppState>) -> Result<()> {
    state.shell_env.reload().await?;
    state.out.changed();
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn detect_engines(state: State<'_, AppState>) -> Result<Vec<EngineStatus>> {
    let env = state.shell_env.current().await;
    crate::engines::detect_engines(&env).await
}

/// The engines installed on this Mac, without asking each for its version or sign-in.
#[tauri::command]
#[specta::specta]
pub async fn installed_engines(state: State<'_, AppState>) -> Result<Vec<EngineKind>> {
    let env = state.shell_env.current().await;
    Ok(crate::engines::installed_engines(&env))
}
