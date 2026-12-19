//! Launch with Windows (L07, D21): the `--autostart` launch flag, the own image path and the
//! launch-time repair of a stale Run value. `--autostart` never elevates or starts System-wide.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use sb_core::api::{AppError, ErrorCode};
use sb_core::autostart::AUTOSTART_ARG;
use sb_engine::Engine;

/// True when the arguments (after the exe) carry `--autostart`: the window stays hidden.
pub fn is_autostart_launch<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> bool {
    args.iter().any(|a| a.as_ref() == AUTOSTART_ARG)
}

/// This launch's own arguments, exe excluded.
pub fn launch_args() -> Vec<OsString> {
    std::env::args_os().skip(1).collect()
}

/// The running process's image path (GetModuleFileNameW), never argv[0].
pub fn own_exe() -> Result<PathBuf, AppError> {
    std::env::current_exe().map_err(|_| AppError::new(ErrorCode::AutostartFailed))
}

/// While autostart is on, repoints the Run value at this exe, but only from the admin-only install
/// dir (T011 check): a copy run from Downloads never takes over autostart. Best effort; logs only.
pub async fn repair_at_launch(engine: Arc<Engine>) {
    let Ok(exe) = own_exe() else {
        return;
    };
    let check_exe = exe.clone();
    let trusted = tauri::async_runtime::spawn_blocking(move || installed_exe(&check_exe))
        .await
        .unwrap_or(false);
    if !trusted {
        return;
    }
    match engine.autostart_repair(exe).await {
        Ok(true) => tracing::info!("autostart: Run value repointed to this install"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "autostart: Run value repair failed"),
    }
}

fn installed_exe(exe: &std::path::Path) -> bool {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return false;
    };
    winnet::pipe_security::install_dir_is_safe(dir, &[name])
}
