//! What the webview asks of a thread: prompts, stops, sessions, and the model it runs on.

use tauri::State;

use crate::attachments::PromptAttachment;
use crate::engines::{EngineKind, EngineOptions, ModelOption, ThreadModels};
use crate::error::Result;
use crate::state::AppState;

use super::{ResumeThreadSessionInput, SentMessage, thread_row};

#[tauri::command]
#[specta::specta]
pub async fn send_thread_prompt(
    thread_id: String,
    text: String,
    attachments: Vec<PromptAttachment>,
    state: State<'_, AppState>,
) -> Result<Option<SentMessage>> {
    super::submit(&state, &thread_id, text, attachments).await
}

/// ⌥↵: cuts the agent off and starts its next turn on the message, instead of steering the
/// turn it's in.
#[tauri::command]
#[specta::specta]
pub async fn interrupt_thread_with_prompt(
    thread_id: String,
    text: String,
    attachments: Vec<PromptAttachment>,
    state: State<'_, AppState>,
) -> Result<Option<SentMessage>> {
    super::interrupt_and_submit(&state, &thread_id, text, attachments).await
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_thread_turn(thread_id: String, state: State<'_, AppState>) -> Result<()> {
    super::stop(&state, &thread_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn pause_thread(thread_id: String, state: State<'_, AppState>) -> Result<()> {
    super::pause(&state, &thread_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn resume_thread(thread_id: String, state: State<'_, AppState>) -> Result<()> {
    super::resume(&state, &thread_id).await
}

/// Like `/clear`: the agent forgets the conversation and the thread starts a fresh one.
#[tauri::command]
#[specta::specta]
pub async fn new_thread_session(thread_id: String, state: State<'_, AppState>) -> Result<()> {
    super::new_session(&state, &thread_id).await
}

/// Picks an earlier conversation in the thread back up: the thread shows it again, and the next
/// prompt's engine resumes the session it ended with.
#[tauri::command]
#[specta::specta]
pub async fn resume_thread_session(
    input: ResumeThreadSessionInput,
    state: State<'_, AppState>,
) -> Result<()> {
    super::resume_session(&state, input).await
}

#[tauri::command]
#[specta::specta]
pub async fn thread_models(thread_id: String, state: State<'_, AppState>) -> Result<ThreadModels> {
    thread_row(&state, &thread_id)?;
    state.engines.thread_models(&thread_id).await
}

/// The models a new thread on `engine` can start on, and the one it starts on unless another
/// is picked; `None` is the default engine.
#[tauri::command]
#[specta::specta]
pub async fn engine_models(
    engine: Option<EngineKind>,
    state: State<'_, AppState>,
) -> Result<ThreadModels> {
    Ok(state
        .engines
        .engine_models(engine_or_default(&state, engine))
        .await)
}

fn engine_or_default(state: &AppState, engine: Option<EngineKind>) -> EngineKind {
    engine.unwrap_or_else(|| crate::settings::Settings::load(&state.store).default_engine())
}

async fn engine_options(state: &AppState, engine: Option<EngineKind>) -> EngineOptions {
    state
        .engines
        .engine_options(engine_or_default(state, engine))
        .await
}

/// A live engine switches before its next turn. The pick is also what the next new thread on
/// the same engine starts on.
#[tauri::command]
#[specta::specta]
pub async fn set_thread_model(
    thread_id: String,
    model: Option<String>,
    state: State<'_, AppState>,
) -> Result<()> {
    let thread = thread_row(&state, &thread_id)?;
    if let Some(model) = &model {
        state
            .engines
            .picked_model(EngineKind::named(&thread.engine), model)?;
    }
    state.engines.set_thread_model(&thread_id, model)
}

#[tauri::command]
#[specta::specta]
pub async fn thread_efforts(thread_id: String, state: State<'_, AppState>) -> Result<ThreadModels> {
    thread_row(&state, &thread_id)?;
    state.engines.thread_efforts(&thread_id).await
}

/// The effort levels a new thread on `engine` can start on; `None` is the default engine.
#[tauri::command]
#[specta::specta]
pub async fn engine_efforts(
    engine: Option<EngineKind>,
    state: State<'_, AppState>,
) -> Result<Vec<ModelOption>> {
    Ok(engine_options(&state, engine).await.efforts)
}

/// `None` goes back to the engine's default. A live engine switches before its next turn.
#[tauri::command]
#[specta::specta]
pub async fn set_thread_effort(
    thread_id: String,
    effort: Option<String>,
    state: State<'_, AppState>,
) -> Result<()> {
    thread_row(&state, &thread_id)?;
    state.engines.set_thread_effort(&thread_id, effort)
}
