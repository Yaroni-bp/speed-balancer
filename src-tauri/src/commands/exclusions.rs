//! L06 exclusion commands (FR-061, FR-064): parse → engine (validation before any file access).

use sb_core::api::{ExcludedApp, ExclusionPathReq};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn exclusions_list(state: State<'_, AppState>) -> Res<Vec<ExcludedApp>> {
    state.engine.exclusions_list().await
}

#[tauri::command]
pub async fn exclusion_add(state: State<'_, AppState>, req: Req) -> Res<Vec<ExcludedApp>> {
    let req: ExclusionPathReq = parse(req)?;
    state.engine.exclusion_add(req).await
}

#[tauri::command]
pub async fn exclusion_remove(state: State<'_, AppState>, req: Req) -> Res<Vec<ExcludedApp>> {
    let req: ExclusionPathReq = parse(req)?;
    state.engine.exclusion_remove(req).await
}

#[tauri::command]
pub async fn apps_with_connections(state: State<'_, AppState>) -> Res<Vec<ExcludedApp>> {
    state.engine.apps_with_connections().await
}
