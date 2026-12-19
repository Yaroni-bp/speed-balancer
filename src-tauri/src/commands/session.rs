use sb_core::api::{NetworkRestoreRes, Session};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn session_start(state: State<'_, AppState>, req: Req) -> Res<Session> {
    state.engine.session_start(parse(req)?).await
}

#[tauri::command]
pub async fn session_stop(state: State<'_, AppState>) -> Res<Session> {
    state.engine.session_stop().await
}

#[tauri::command]
pub async fn session_set_balancing(state: State<'_, AppState>, req: Req) -> Res<Session> {
    state.engine.session_set_balancing(parse(req)?).await
}

#[tauri::command]
pub async fn network_restore(state: State<'_, AppState>) -> Res<NetworkRestoreRes> {
    state.engine.network_restore().await
}
