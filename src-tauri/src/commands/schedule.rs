//! L02 scheduler commands (T032): parse + validate → engine. The schedule itself is edited via
//! `settings_update`; the gate runs in the engine.

use sb_core::api::{DownloadIdReq, DownloadSummary};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn download_start_now(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    let req: DownloadIdReq = parse(req)?;
    state.engine.download_start_now(req).await
}
