//! Speed Balancer desktop shell (Tauri v2): commands, events, tray, single instance, toasts, and the
//! Windows platform for sb-engine. Windows-only (ARCHITECTURE §2).
#![cfg(windows)]

mod args;
mod autostart;
mod commands;
mod events;
mod handoff_pipe;
mod i18n;
mod logging;
mod notify;
mod platform;
mod quit;
mod startup;
mod state;
mod tray;

use tauri::ipc::Invoke;
use tauri::{AppHandle, Window, WindowEvent};

pub const MAIN_WINDOW: &str = "main";

pub fn run() {
    let result = tauri::Builder::default()
        // First: a second launch must reach the running instance before anything else starts.
        .plugin(tauri_plugin_single_instance::init(on_second_instance))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(handlers())
        .setup(|app| startup::setup(app).map_err(Into::into))
        .on_window_event(on_window_event)
        .run(tauri::generate_context!());
    if let Err(e) = result {
        tracing::error!(error = %e, "app stopped with an error");
    }
}

/// The 38 contract commands; each also needs its `allow-…` entry in capabilities/main.json.
fn handlers() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::app_bootstrap,
        commands::app_quit,
        commands::channels::channel_select,
        commands::channels::channel_set_limit,
        commands::channels::channel_set_role,
        commands::channels::channel_set_cap,
        commands::channels::channel_cap_reset,
        commands::exclusions::exclusions_list,
        commands::exclusions::exclusion_add,
        commands::exclusions::exclusion_remove,
        commands::exclusions::apps_with_connections,
        commands::session::session_start,
        commands::session::session_stop,
        commands::session::session_set_balancing,
        commands::session::network_restore,
        commands::downloads::link_probe,
        commands::downloads::torrent_inspect,
        commands::downloads::torrent_inspect_cancel,
        commands::downloads::download_add,
        commands::downloads::download_pause,
        commands::downloads::download_resume,
        commands::downloads::download_retry,
        commands::downloads::download_remove,
        commands::downloads::download_open,
        commands::settings::settings_update,
        commands::details::download_details,
        commands::details::download_focus,
        commands::bulk::download_bulk,
        commands::schedule::download_start_now,
        commands::seed::torrent_seed_start,
        commands::seed::torrent_seed_stop,
        commands::autostart::autostart_get,
        commands::autostart::autostart_set,
        commands::system::system_open,
        commands::handoff::extension_open_folder,
        commands::handoff::handoff_discard,
        commands::stats::stats_history,
        commands::stats::stats_clear,
    ]
}

/// A second launch with a link, magnet or `.torrent`: only pre-fills the add dialog, then focuses us.
/// An `--autostart` launch never shows the window; `--from-browser` and every other launch do.
fn on_second_instance(app: &AppHandle, argv: Vec<String>, _cwd: String) {
    let args = argv.get(1..).unwrap_or_default();
    let items = sb_core::input::parse_incoming(args);
    events::emit_incoming(app, items);
    if !autostart::is_autostart_launch(args) {
        tray::show_main(app);
    }
}

/// Closing the window hides it to the tray; downloads and the session keep running (FR-023).
fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && window.label() == MAIN_WINDOW
    {
        api.prevent_close();
        let _ = window.hide();
    }
}
