//! L07 autostart commands (T031): the registry is the truth (D21); the Run data comes only from
//! this process's own image path, never from the request.

use sb_core::api::{Autostart, AutostartSetReq};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::autostart::own_exe;
use crate::state::AppState;

#[tauri::command]
pub async fn autostart_get(state: State<'_, AppState>) -> Res<Autostart> {
    Ok(state.engine.autostart_status().await?)
}

#[tauri::command]
pub async fn autostart_set(state: State<'_, AppState>, req: Req) -> Res<Autostart> {
    let AutostartSetReq { enabled } = parse(req)?;
    Ok(state.engine.autostart_set(enabled, own_exe()?).await?)
}
