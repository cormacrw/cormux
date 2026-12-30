//! What Settings asks of the runner. Turning it on and off, its port and the battery floor are
//! settings like any other; these are the two things that aren't.

use tauri::State;

use crate::error::Result;
use crate::settings::Settings;
use crate::state::AppState;

use super::RemotePairing;

/// A fresh pairing code for a phone to scan, replacing any shown before.
#[tauri::command]
#[specta::specta]
pub async fn remote_begin_pairing(state: State<'_, AppState>) -> Result<RemotePairing> {
    let settings = Settings::load(&state.store);
    state
        .remote
        .begin_pairing(&settings, crate::time::unix_ms())
}

/// Turns a paired phone away for good; it has to pair again to come back.
#[tauri::command]
#[specta::specta]
pub async fn remote_revoke_device(device_id: String, state: State<'_, AppState>) -> Result<()> {
    let revoked = state.remote.revoke(&device_id);
    state.out.changed();
    revoked
}
