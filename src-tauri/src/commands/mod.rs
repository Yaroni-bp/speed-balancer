//! The 38 commands of contracts/tauri-ipc.ts v4: parse + validate → engine → `AppError`, one file per feature.
//! Elevating calls (System-wide `session_start`, `network_restore`) are reachable only from here;
//! the tray starts App-only sessions, which never elevate.

pub mod autostart;
pub mod bulk;
pub mod channels;
pub mod details;
pub mod downloads;
pub mod exclusions;
pub mod handoff;
pub mod schedule;
pub mod seed;
pub mod session;
pub mod settings;
pub mod stats;
pub mod system;

use sb_core::api::{AppError, Autostart, AutostartApproval, Bootstrap};
use serde_json::Value;
use tauri::{AppHandle, State};

use crate::quit;
use crate::state::AppState;

type Res<T> = Result<T, AppError>;
type Req = Option<Value>;

/// `autostart` is read from the registry, as `autostart_get` does; offers that arrived before the
/// UI listened ride in `handoffs`.
#[tauri::command]
pub async fn app_bootstrap(state: State<'_, AppState>) -> Res<Bootstrap> {
    let engine = &state.engine;
    let autostart = engine.autostart_status().await.unwrap_or_else(|e| {
        // Bootstrap must not fail on the registry; the switch then shows off.
        tracing::warn!(error = %e, "autostart status unreadable at bootstrap");
        Autostart {
            enabled: false,
            approval: AutostartApproval::Approved,
        }
    });
    Ok(Bootstrap {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        settings: engine.settings(),
        channels: engine.channels(),
        session: engine.session(),
        downloads: engine.downloads().await,
        notices: state.notices(),
        incoming: state.take_incoming(),
        schedule_status: engine.schedule_status(),
        autostart,
        browser: engine.browser_integration(),
        handoffs: engine.handoffs(),
        torrent_incoming: engine.torrent_incoming(),
    })
}

#[tauri::command]
pub async fn app_quit(app: AppHandle) -> Res<()> {
    quit::quit(app).await;
    Ok(())
}
