//! L10 statistics commands (T069): per-channel traffic history and clearing it.

use sb_core::api::{StatsHistoryReq, UsageHistory};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

/// FR-065/066: one range per call.
#[tauri::command]
pub async fn stats_history(state: State<'_, AppState>, req: Req) -> Res<UsageHistory> {
    let req: StatsHistoryReq = parse(req)?;
    state.engine.stats_history(req).await
}

/// FR-067: takes no arguments; never touches data caps.
#[tauri::command]
pub async fn stats_clear(state: State<'_, AppState>) -> Res<()> {
    state.engine.stats_clear().await
}
