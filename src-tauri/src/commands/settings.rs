use sb_core::api::{AppError, ErrorCode, SessionState, Settings, SettingsUpdateReq};
use tauri::State;

use super::{Req, Res};
use crate::args::parse;
use crate::state::AppState;

/// Balancing goes through the session controller (it also tells a running helper); the mode
/// changes only while the session is off (qa/security-T010 Nit). The whole request is validated
/// before anything is applied, so a bad field leaves balancing unchanged.
#[tauri::command]
pub async fn settings_update(state: State<'_, AppState>, req: Req) -> Res<Settings> {
    let mut req: SettingsUpdateReq = parse(req)?;
    let engine = &state.engine;
    engine.settings().merged(&req)?;
    let session = engine.session();
    let mode_change = req.mode.is_some_and(|m| m != session.mode);
    if mode_change && session.state != SessionState::Off {
        return Err(AppError::new(ErrorCode::InvalidState));
    }
    if let Some(balancing) = req.balancing.take() {
        let balancing_req = sb_core::api::SessionBalancingReq { balancing };
        engine.session_set_balancing(balancing_req).await?;
    }
    engine.update_settings(req).await
}
