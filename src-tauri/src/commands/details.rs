//! L15 drawer commands (T028): static details once, live data via `stats:tick` focus.

use sb_core::api::DownloadDetails;
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn download_details(state: State<'_, AppState>, req: Req) -> Res<DownloadDetails> {
    state.engine.download_details(parse(req)?).await
}

#[tauri::command]
pub async fn download_focus(state: State<'_, AppState>, req: Req) -> Res<()> {
    state.engine.download_focus(parse(req)?).await
}
