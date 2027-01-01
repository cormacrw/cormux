//! Quitting stops every agent wherever it is, so while any thread still has work to finish,
//! Cormux asks first. Every way out comes through [`holds`]: Cmd+Q and the Dock's Quit (macOS's
//! `applicationShouldTerminate:`, which Tauri doesn't surface), closing the window when that
//! quits, and the menu-bar item's Quit. Logging out or shutting down isn't held, because macOS
//! would sit waiting on the answer.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::menu_bar;
use crate::model::ThreadStatus;
use crate::state::AppState;
use crate::store::types::ThreadRow;
use crate::usage_log;

/// How many threads the question names before it counts the rest.
const NAMED: usize = 6;

#[derive(Default)]
pub struct QuitGuard {
    /// The user said to quit anyway, so nothing holds the next request.
    confirmed: AtomicBool,
    /// The question is on screen: another request waits on it rather than asking again.
    asking: AtomicBool,
    /// Agents and apps are stopped once, however many exit events follow.
    shut_down: AtomicBool,
}

/// Whether to hold a quit request. When it holds one it asks the user, and their yes quits.
/// Anything that stops it looking (no state yet, a store error) lets the quit go ahead.
pub fn holds(app: &AppHandle) -> bool {
    let (Some(guard), Some(state)) = (app.try_state::<QuitGuard>(), app.try_state::<AppState>())
    else {
        return false;
    };
    if guard.confirmed.load(Ordering::SeqCst) {
        return false;
    }
    let threads = match state.store.unfinished_threads() {
        Ok(threads) => threads,
        Err(error) => {
            log::warn!("listing unfinished threads before quitting: {error}");
            return false;
        }
    };
    let Some(warning) = warning(&threads) else {
        return false;
    };
    if !guard.asking.swap(true, Ordering::SeqCst) {
        ask(app, warning);
    }
    true
}

/// Records the quit, then stops every agent and every app Run started. The first call does it;
/// later ones return.
pub fn shutdown(app: &AppHandle) {
    let Some(guard) = app.try_state::<QuitGuard>() else {
        return;
    };
    if guard.shut_down.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        usage_log::session::quit(&state.store);
        state.engines.kill_all();
        state.process.stop_all();
        // The process exits without dropping the store, which would commit the last streamed
        // chunks. The engines were only told to stop and their pumps may still be writing;
        // once closed out, the store commits each of those writes at once instead of batching.
        if let Err(error) = state.store.close_out() {
            log::warn!("closing out the database: {error}");
        }
    }
}

fn ask(app: &AppHandle, warning: Warning) {
    // The window, so the question has somewhere to sit and the threads it names are in view.
    menu_bar::show_window(app);
    let mut dialog = app
        .dialog()
        .message(warning.message)
        .title(warning.title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit Anyway".into(),
            "Cancel".into(),
        ));
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.parent(&window);
    }
    let app = app.clone();
    dialog.show(move |quit| {
        let guard = app.state::<QuitGuard>();
        guard.asking.store(false, Ordering::SeqCst);
        if quit {
            guard.confirmed.store(true, Ordering::SeqCst);
            app.exit(0);
        }
    });
}

#[derive(Debug, PartialEq)]
struct Warning {
    title: String,
    message: String,
}

/// The question for quitting with `threads` unfinished, each with its workspace's name; none
/// when nothing would be cut off.
fn warning(threads: &[(ThreadRow, String)]) -> Option<Warning> {
    let mut lines: Vec<String> = Vec::new();
    for (thread, workspace) in threads {
        // A workspace's own Lead is the thread the sidebar shows by its name.
        let name = if thread.is_own() {
            workspace.clone()
        } else {
            format!("{workspace} › {}", thread.title)
        };
        let doing = match thread.status {
            ThreadStatus::Provisioning => "setting up",
            ThreadStatus::Paused => "paused",
            _ => "working",
        };
        let line = format!("• {name} ({doing})");
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    let count = lines.len();
    if count == 0 {
        return None;
    }
    if count > NAMED {
        lines.truncate(NAMED);
        lines.push(format!("…and {} more", count - NAMED));
    }
    let title = if count == 1 {
        "A thread hasn't finished".to_string()
    } else {
        format!("{count} threads haven't finished")
    };
    let mut message = lines.join("\n");
    message.push_str(
        "\n\nQuitting stops them where they are. What they've done so far is kept, and a new \
         message picks each one back up.",
    );
    if threads
        .iter()
        .any(|(thread, _)| thread.status == ThreadStatus::Provisioning)
    {
        message.push_str(" Setup that was running will need retrying.");
    }
    Some(Warning { title, message })
}

#[cfg(target_os = "macos")]
pub use macos::install;

/// Cmd+Q, the Dock's Quit and AppleScript's `quit` all end in `-[NSApplication terminate:]`,
/// which asks the app delegate `applicationShouldTerminate:` and otherwise quits outright. tao's
/// delegate doesn't answer it and Tauri has no event for it, so Cormux adds the answer itself.
#[cfg(target_os = "macos")]
mod macos {
    use std::sync::OnceLock;

    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, ffi, msg_send, sel};
    use tauri::AppHandle;

    static APP: OnceLock<AppHandle> = OnceLock::new();

    /// `NSTerminateCancel` and `NSTerminateNow`.
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    /// `keyAEQuitReason`, the `'why?'` attribute a logout, restart or shutdown's quit event has.
    const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

    /// Answers `applicationShouldTerminate:` for the app. Call it once, on the main thread, after
    /// the event loop has set its delegate (anywhere in `setup`).
    pub fn install(app: &AppHandle) {
        if APP.set(app.clone()).is_err() {
            return;
        }
        // SAFETY: on the main thread, as AppKit requires. The delegate is tao's own class, which
        // lives as long as the app; adding a method to a registered class is allowed, and
        // `should_terminate` has the signature the `Q@:@` encoding describes.
        unsafe {
            let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![ns_app, delegate];
            let Some(delegate) = delegate.as_ref() else {
                log::warn!("no app delegate yet, so quitting won't ask first");
                return;
            };
            let class = delegate.class() as *const AnyClass as *mut AnyClass;
            let imp = std::mem::transmute::<
                extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
                Imp,
            >(should_terminate);
            let added = ffi::class_addMethod(
                class,
                sel!(applicationShouldTerminate:),
                imp,
                c"Q@:@".as_ptr(),
            );
            if !added.as_bool() {
                log::warn!("the app delegate already answers applicationShouldTerminate:");
            }
        }
    }

    extern "C-unwind" fn should_terminate(
        _delegate: *mut AnyObject,
        _cmd: Sel,
        _sender: *mut AnyObject,
    ) -> usize {
        let Some(app) = APP.get() else {
            return NOW;
        };
        if session_ending() || !super::holds(app) {
            NOW
        } else {
            CANCEL
        }
    }

    /// The quit comes from a logout, restart or shutdown, which macOS doesn't let an app wait on
    /// a question for.
    fn session_ending() -> bool {
        // SAFETY: on the main thread, inside `terminate:`; each call is a plain getter whose
        // result is checked for nil before use.
        unsafe {
            let manager: *mut AnyObject =
                msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
            let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
            if event.is_null() {
                return false;
            }
            let reason: *mut AnyObject =
                msg_send![event, attributeDescriptorForKeyword: QUIT_REASON];
            !reason.is_null()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::fixtures::thread;

    fn helper(id: &str, title: &str, status: ThreadStatus) -> ThreadRow {
        let mut row = thread(id, "w", status);
        row.role = None;
        row.title = title.into();
        row
    }

    #[test]
    fn nothing_unfinished_means_nothing_to_ask() {
        assert_eq!(warning(&[]), None);
    }

    #[test]
    fn one_thread_is_named_by_its_workspace() {
        let found = warning(&[(thread("t", "w", ThreadStatus::Running), "Fix login".into())]);
        let found = found.unwrap();
        assert_eq!(found.title, "A thread hasn't finished");
        assert!(found.message.starts_with("• Fix login (working)\n\n"));
        assert!(!found.message.contains("Setup"));
    }

    #[test]
    fn sub_threads_are_named_under_their_workspace_and_says_what_each_is_doing() {
        let payments = thread("p", "w3", ThreadStatus::Paused);
        let found = warning(&[
            (
                thread("lead", "w", ThreadStatus::Running),
                "Fix login".into(),
            ),
            (
                helper("h", "Write tests", ThreadStatus::Running),
                "Fix login".into(),
            ),
            (payments, "Payments".into()),
            (
                thread("new", "w2", ThreadStatus::Provisioning),
                "New idea".into(),
            ),
        ])
        .unwrap();
        assert_eq!(found.title, "4 threads haven't finished");
        assert!(found.message.starts_with(
            "• Fix login (working)\n• Fix login › Write tests (working)\n\
             • Payments (paused)\n• New idea (setting up)\n\n"
        ));
        assert!(
            found
                .message
                .ends_with("Setup that was running will need retrying.")
        );
    }

    #[test]
    fn a_workspace_named_twice_the_same_way_is_listed_once() {
        let second = thread("old", "w", ThreadStatus::Running);
        let found = warning(&[
            (
                thread("lead", "w", ThreadStatus::Running),
                "Fix login".into(),
            ),
            (second, "Fix login".into()),
        ])
        .unwrap();
        assert_eq!(found.title, "A thread hasn't finished");
    }

    #[test]
    fn a_long_list_names_the_first_few_and_counts_the_rest() {
        let threads: Vec<_> = (0..9)
            .map(|n| {
                (
                    thread(&n.to_string(), "w", ThreadStatus::Running),
                    format!("T{n}"),
                )
            })
            .collect();
        let found = warning(&threads).unwrap();
        assert_eq!(found.title, "9 threads haven't finished");
        assert!(found.message.contains("• T5 (working)\n…and 3 more\n\n"));
        assert!(!found.message.contains("T6"));
    }
}
