//! The menu-bar item shown while the remote runner is on. With the runner on, closing the window
//! only hides it, because quitting would stop every agent and cut the phone off; this item is
//! then what says Cormux is still running, and how to get the window back or really quit.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Window, WindowEvent};

use crate::menu::APP_NAME;
use crate::quit_guard;
use crate::remote::{RemoteState, Shown};
use crate::settings::Settings;
use crate::state::AppState;

const TRAY: &str = "runner";
const STATUS: &str = "runner-status";
const OPEN: &str = "runner-open";
const QUIT: &str = "runner-quit";

pub fn show_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

/// Closing the main window with the runner on hides it and leaves the app running. With it off,
/// closing the window quits, so it waits on the user's yes while threads are unfinished.
pub fn window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != "main" {
        return;
    }
    let runner_on = window
        .app_handle()
        .try_state::<AppState>()
        .is_some_and(|state| Settings::load(&state.store).remote_enabled);
    if runner_on {
        api.prevent_close();
        let _ = window.hide();
    } else if quit_guard::holds(window.app_handle()) {
        api.prevent_close();
    }
}

fn status_line(shown: &Shown) -> String {
    match (shown.state, &shown.address) {
        (RemoteState::Listening, Some(address)) => {
            format!("Runner on · {address}:{}", shown.port)
        }
        (RemoteState::Failed, _) => format!("Runner can't listen on port {}", shown.port),
        (RemoteState::Off, _) => "Runner off".into(),
        _ => "Runner waiting for Tailscale".into(),
    }
}

/// Adds the item, hidden, and shows it whenever the runner is on, for the life of the app.
pub fn start(app: &AppHandle, state: &AppState) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, STATUS, "Runner off", false, None::<&str>)?;
    let open = MenuItem::with_id(app, OPEN, format!("Open {APP_NAME}"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, format!("Quit {APP_NAME}"), true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&status, &PredefinedMenuItem::separator(app)?, &open, &quit],
    )?;
    let tray = TrayIconBuilder::with_id(TRAY)
        .icon(Image::from_bytes(include_bytes!("../icons/menu-bar.png"))?)
        .icon_as_template(true)
        .tooltip(format!("{APP_NAME} runner"))
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN => show_window(app),
            QUIT => app.exit(0),
            _ => {}
        })
        .build(app)?;
    tray.set_visible(false)?;

    let mut shown = state.remote.shown();
    tauri::async_runtime::spawn(async move {
        loop {
            let now = shown.borrow_and_update().clone();
            if let Err(error) = tray.set_visible(now.state != RemoteState::Off) {
                log::warn!("showing the menu-bar item: {error}");
            }
            if let Err(error) = status.set_text(status_line(&now)) {
                log::warn!("updating the menu-bar item: {error}");
            }
            if shown.changed().await.is_err() {
                return;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_says_where_the_runner_is_or_why_it_isnt() {
        let shown = |state, address: Option<&str>| Shown {
            state,
            port: 47600,
            address: address.map(str::to_string),
        };
        assert_eq!(
            status_line(&shown(RemoteState::Listening, Some("100.65.0.2"))),
            "Runner on · 100.65.0.2:47600"
        );
        assert_eq!(
            status_line(&shown(RemoteState::WaitingForTailscale, None)),
            "Runner waiting for Tailscale"
        );
        assert_eq!(
            status_line(&shown(RemoteState::Failed, Some("100.65.0.2"))),
            "Runner can't listen on port 47600"
        );
    }
}
