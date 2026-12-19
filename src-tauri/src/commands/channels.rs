use sb_core::api::{Channel, ChannelCapReq, ChannelIdReq, ChannelLimitReq, ChannelRoleReq};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

#[tauri::command]
pub async fn channel_select(state: State<'_, AppState>, req: Req) -> Res<Channel> {
    state.engine.select_channel(parse(req)?).await
}

/// L03: per-channel speed limit, persisted by adapter GUID.
#[tauri::command]
pub async fn channel_set_limit(state: State<'_, AppState>, req: Req) -> Res<Channel> {
    let req: ChannelLimitReq = parse(req)?;
    state.engine.channel_set_limit(req).await
}

/// L05: main or backup, persisted by adapter GUID.
#[tauri::command]
pub async fn channel_set_role(state: State<'_, AppState>, req: Req) -> Res<Channel> {
    let req: ChannelRoleReq = parse(req)?;
    state.engine.channel_set_role(req).await
}

/// L04: set, replace or remove the channel's data cap.
#[tauri::command]
pub async fn channel_set_cap(state: State<'_, AppState>, req: Req) -> Res<Channel> {
    let req: ChannelCapReq = parse(req)?;
    state.engine.channel_set_cap(req).await
}

/// L04 "Reset now".
#[tauri::command]
pub async fn channel_cap_reset(state: State<'_, AppState>, req: Req) -> Res<Channel> {
    let req: ChannelIdReq = parse(req)?;
    state.engine.channel_cap_reset(req).await
}
