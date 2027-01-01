mod app;
mod approvals;
mod attachments;
mod bus;
mod changes;
mod engines;
mod entities;
mod environment;
mod error;
mod feedback;
mod git;
mod github;
mod harness_config;
mod host_tools;
mod html_preview;
mod ipc;
mod llm;
mod media;
mod menu;
mod menu_bar;
mod merge_cleanup;
mod message_media;
mod metrics;
mod model;
mod naming;
mod orchestration;
mod paths;
mod power;
mod process;
mod process_tree;
mod provisioning;
mod quit_guard;
mod remote;
mod repos;
mod schedule;
mod settings;
mod shell_env;
mod skills;
mod snapshot;
mod snooze;
mod stack;
mod state;
mod store;
mod sync;
mod teardown;
mod terminal;
mod thread_controls;
mod thread_media;
mod thread_runtime;
mod time;
mod timeline;
mod transcript;
mod turn;
mod usage_log;
mod window_activity;
mod workspace_git;
mod workspace_start;
mod workspaces;
mod worktree_copy;

use std::sync::Arc;
use std::time::Duration;

use ipc::events::{MemorySampled, TauriOutput};
use ipc::subscriptions::Subscriptions;
use state::AppState;
use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_specta::Event;
use window_activity::WindowActivity;

/// What each owner puts back after a quit, in order: owners that read which turns were in flight
/// go before `workspaces::restore_after_quit` ends them.
const ON_RESTART: &[state::OnRestart] = &[approvals::on_restart, workspaces::restore_after_quit];

/// The features that react to what happens in the core; the bus hands each event to them in
/// `bus::Listener` order.
fn start_listeners(state: &AppState) {
    thread_media::start(state);
    feedback::start(&state.bus, &state.out, &state.store);
    orchestration::start(state);
}

pub fn run() {
    let ipc = ipc::builder();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(ipc.invoke_handler())
        .manage(html_preview::HtmlPreviews::default())
        .register_uri_scheme_protocol(html_preview::SCHEME, |ctx, request| {
            let previews = ctx.app_handle().state::<html_preview::HtmlPreviews>();
            html_preview::respond(&previews, request.uri())
        })
        .on_menu_event(|app, event| {
            menu::handle(app, event.id().as_ref());
        })
        .on_page_load(|webview, payload| {
            // The first load can come before `setup` has managed it, with nothing to cancel.
            if payload.event() == PageLoadEvent::Started
                && let Some(subs) = webview.try_state::<Subscriptions>()
            {
                subs.cancel_all();
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                usage_log::session::focus_changed(*focused);
                window_activity::focus_changed(window.app_handle(), *focused);
            }
            menu_bar::window_event(window, event);
        })
        .setup(move |app| {
            let log_level = if cfg!(debug_assertions) {
                log::LevelFilter::Info
            } else {
                log::LevelFilter::Warn
            };

            app.handle().plugin(
                tauri_plugin_log::Builder::default()
                    .level(log_level)
                    .build(),
            )?;

            ipc.mount_events(app);
            app.set_menu(menu::build(app.handle())?)?;

            app.manage(WindowActivity::new());
            app.manage(quit_guard::QuitGuard::default());
            #[cfg(target_os = "macos")]
            quit_guard::install(app.handle());
            app.manage(Subscriptions::new());
            let state = AppState::new(
                paths::DataDir::for_app(app.path().app_data_dir()?),
                Arc::new(TauriOutput(app.handle().clone())),
                ON_RESTART,
            )?;
            app.asset_protocol_scope()
                .allow_directory(state.data_dir.media(), true)?;
            state.diffs.start();
            state.engines.spawn_idle_reaper();
            app.manage(state.clone());
            usage_log::session::started(&state.store);

            host_tools::start(&state);
            remote::start(&state);
            menu_bar::start(app.handle(), &state)?;
            turn::start_settling(&state);
            start_listeners(&state);
            let focus = app.handle().clone();
            let events = app.handle().clone();
            metrics::start(
                &state,
                move || focus.state::<WindowActivity>().is_focused(),
                move |sample| {
                    let _ = MemorySampled { sample }.emit(&events);
                },
            );
            let env = state.shell_env.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = env.load_or_inherit().await {
                    log::warn!("shell env load failed: {error}");
                }
            });
            state.process.remove_stale_logs_later();
            let focus = app.handle().clone();
            workspace_git::start(&state, move || focus.state::<WindowActivity>().is_focused());
            github::start(&state);
            merge_cleanup::start(&state);
            schedule::start(&state);

            // The window starts hidden and the app shows it once it has painted. If
            // that never happens (a startup error), show it anyway rather than
            // leave Cormux running with no window.
            let fallback = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(4)).await;
                if let Some(window) = fallback.get_webview_window("main")
                    && !window.is_visible().unwrap_or(true)
                {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            });

            log::info!("Cormux core started");
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Cormux")
        .run(|app, event| match event {
            // `app.exit`, as the menu-bar item's Quit calls it. One from the last window closing
            // has no code: the window was asked first, and is gone by now.
            RunEvent::ExitRequested { code, api, .. } => {
                if code.is_some_and(|code| code != tauri::RESTART_EXIT_CODE)
                    && quit_guard::holds(app)
                {
                    api.prevent_exit();
                } else {
                    quit_guard::shutdown(app);
                }
            }
            // Cmd+Q and the Dock's Quit end here without an `ExitRequested`.
            RunEvent::Exit => quit_guard::shutdown(app),
            // A click on the dock icon, which is how the window comes back after closing it
            // with the runner on.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => menu_bar::show_window(app),
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ApprovalStatus;
    use crate::model::{ThreadStatus, WorkspaceLifecycle};
    use crate::store::Store;

    fn restart(store: &Store) {
        for on_restart in ON_RESTART {
            on_restart(store).unwrap();
        }
    }

    #[test]
    fn a_restart_ends_the_turns_that_were_running() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w", WorkspaceLifecycle::Paused);
        store
            .with_conn(|conn| {
                conn.execute_batch(
                    "PRAGMA foreign_keys = OFF;
                     INSERT INTO threads (id, workspace_id, title, engine, status) VALUES
                        ('busy', 'w', 'Lead', 'claude', 'running'),
                        ('held', 'w', 'Helper', 'claude', 'paused'),
                        ('setup', 'w2', 'Lead', 'claude', 'provisioning');
                     INSERT INTO approvals (id, thread_id, status, tool, payload) VALUES
                        ('stale', 'busy', 'pending', 'execute', '{}'),
                        ('done', 'busy', 'approved', 'execute', '{}');",
                )?;
                Ok(())
            })
            .unwrap();

        restart(&store);

        let approval = |id: &str| store.get_approval(id).unwrap().unwrap().status;
        assert_eq!(approval("stale"), ApprovalStatus::Denied);
        assert_eq!(approval("done"), ApprovalStatus::Approved);
        let status = |id: &str| store.thread_by_id(id).unwrap().unwrap().status;
        assert_eq!(status("busy"), ThreadStatus::Idle);
        assert_eq!(status("held"), ThreadStatus::Idle);
        assert_eq!(status("setup"), ThreadStatus::Provisioning);
        let workspace = store.workspace_by_id("w").unwrap().unwrap();
        assert_eq!(workspace.status, WorkspaceLifecycle::Idle);
    }

    /// A quit mid-setup used to leave it `provisioning`, which Retry and Skip refuse, and a
    /// quit mid-teardown `tearingDown`, which teardown refuses: stuck for good either way.
    #[test]
    fn a_restart_hands_back_interrupted_setups_and_teardowns() {
        let store = Store::in_memory().unwrap();
        for (id, status) in [
            ("setting-up", WorkspaceLifecycle::Provisioning),
            ("torn-mid-turn", WorkspaceLifecycle::TearingDown),
            ("torn-mid-setup", WorkspaceLifecycle::TearingDown),
            ("torn-empty", WorkspaceLifecycle::TearingDown),
        ] {
            store.seed_workspace(id, status);
        }
        store.seed_thread("lead", "setting-up", ThreadStatus::Provisioning);
        store.seed_thread("busy", "torn-mid-turn", ThreadStatus::Running);
        store.seed_thread("setup", "torn-mid-setup", ThreadStatus::Provisioning);

        restart(&store);

        let status = |id: &str| store.workspace_by_id(id).unwrap().unwrap().status;
        assert_eq!(status("setting-up"), WorkspaceLifecycle::ProvisioningFailed);
        assert_eq!(status("torn-mid-turn"), WorkspaceLifecycle::Idle);
        assert_eq!(
            status("torn-mid-setup"),
            WorkspaceLifecycle::ProvisioningFailed
        );
        assert_eq!(status("torn-empty"), WorkspaceLifecycle::Ready);
    }
}
