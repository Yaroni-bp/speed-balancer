//! Allowlisted Windows pages (T031): the request names an enum target, never a URI.

use sb_core::api::{AppError, ErrorCode, SystemOpenReq, SystemPage};

use super::{Req, Res};
use crate::args::parse;

/// Windows Settings → Apps → Startup (FR-041).
const STARTUP_APPS_URI: &str = "ms-settings:startupapps";

#[tauri::command]
pub async fn system_open(req: Req) -> Res<()> {
    let SystemOpenReq { target } = parse(req)?;
    let uri = match target {
        SystemPage::StartupApps => STARTUP_APPS_URI,
    };
    let opened =
        tauri::async_runtime::spawn_blocking(move || winnet::shell::open_settings_page(uri))
            .await
            .map_err(|_| AppError::new(ErrorCode::Internal))?;
    opened.map_err(|e| {
        tracing::warn!(error = %e, "could not open a Windows settings page");
        AppError::new(ErrorCode::Internal)
    })
}
