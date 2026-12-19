//! L14 bulk command (T029): pause, resume or remove many items in one call.

use sb_core::api::BulkResult;
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn download_bulk(state: State<'_, AppState>, req: Req) -> Res<BulkResult> {
    state.engine.download_bulk(parse(req)?).await
}
