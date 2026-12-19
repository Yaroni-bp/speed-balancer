//! Quit (`app_quit`, tray Quit): stop System-wide (network back ≤ 5 s), save download progress, exit.

use std::sync::atomic::{AtomicBool, Ordering};

use sb_core::api::{SessionMode, SessionState};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

static QUITTING: AtomicBool = AtomicBool::new(false);

/// Runs once; a second Quit while the first is in progress does nothing.
pub async fn quit(app: AppHandle) {
    if QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        let engine = state.engine.clone();
        let session = engine.session();
        // App-only stays as it was, so it comes back on at the next launch (FR-016).
        let system_on =
            session.mode == SessionMode::SystemWide && session.state != SessionState::Off;
        if system_on && let Err(e) = engine.session_stop().await {
            tracing::warn!(code = ?e.code, "stopping System-wide at quit failed");
        }
        engine.shutdown_flushed().await;
    }
    tracing::info!("quit");
    app.exit(0);
}
