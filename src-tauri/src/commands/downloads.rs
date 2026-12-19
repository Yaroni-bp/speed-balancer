use sb_core::api::{
    DownloadAddReq, DownloadOpenReq, DownloadSummary, LinkProbeResult, TorrentMeta,
};
use tauri::State;

use super::{Req, Res};
use crate::args::{check_save_dir, parse};
use crate::state::AppState;

#[tauri::command]
pub async fn link_probe(state: State<'_, AppState>, req: Req) -> Res<LinkProbeResult> {
    state.engine.link_probe(parse(req)?).await
}

#[tauri::command]
pub async fn torrent_inspect(state: State<'_, AppState>, req: Req) -> Res<TorrentMeta> {
    state.engine.torrent_inspect(parse(req)?).await
}

#[tauri::command]
pub async fn torrent_inspect_cancel(state: State<'_, AppState>, req: Req) -> Res<()> {
    state.engine.torrent_inspect_cancel(parse(req)?)
}

#[tauri::command]
pub async fn download_add(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    let req: DownloadAddReq = parse(req)?;
    check_save_dir(&req.save_dir).await?;
    state.engine.download_add(req).await
}

#[tauri::command]
pub async fn download_pause(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    state.engine.download_pause(parse(req)?).await
}

#[tauri::command]
pub async fn download_resume(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    state.engine.download_resume(parse(req)?).await
}

#[tauri::command]
pub async fn download_retry(state: State<'_, AppState>, req: Req) -> Res<DownloadSummary> {
    state.engine.download_retry(parse(req)?).await
}

#[tauri::command]
pub async fn download_remove(state: State<'_, AppState>, req: Req) -> Res<()> {
    state.engine.download_remove(parse(req)?).await
}

/// The path comes from the store by id (never from the webview) and is opened only while the file
/// is still the one the item wrote (SECURITY T011 CF-1, T008b).
#[tauri::command]
pub async fn download_open(state: State<'_, AppState>, req: Req) -> Res<()> {
    let req: DownloadOpenReq = parse(req)?;
    state.engine.download_open(req).await
}
