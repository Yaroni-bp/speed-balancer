//! L12 seeding commands (T030): parse + validate → engine. Seeding reads files read-only through
//! the engine's seeding session; nothing here touches the files.

use sb_core::api::{DownloadIdReq, DownloadSummary};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn torrent_seed_start(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    let req: DownloadIdReq = parse(req)?;
    state.engine.torrent_seed_start(&req).await
}

#[tauri::command]
pub async fn torrent_seed_stop(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    let req: DownloadIdReq = parse(req)?;
    state.engine.torrent_seed_stop(&req).await
}
