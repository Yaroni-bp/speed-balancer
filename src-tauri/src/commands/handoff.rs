//! L01 browser handoff commands (T034): parse + validate → engine. Offers themselves arrive over the
//! handoff pipe (`handoff_pipe.rs`), never through a command.

use sb_core::api::{ExtensionFolderReq, HandoffIdReq};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn handoff_discard(state: State<'_, AppState>, req: Req) -> Res<()> {
    let req: HandoffIdReq = parse(req)?;
    state.engine.handoff_discard(req)
}

#[tauri::command]
pub async fn extension_open_folder(state: State<'_, AppState>, req: Req) -> Res<()> {
    let req: ExtensionFolderReq = parse(req)?;
    state.engine.extension_open_folder(req).await
}
