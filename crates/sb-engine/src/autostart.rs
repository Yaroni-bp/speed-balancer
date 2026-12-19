//! Launch with Windows (L07, ARCHITECTURE §15.5): toggle and launch repair of the app's own Run value
//! through the `Autostart` platform trait. The registry is the truth; nothing is persisted here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sb_core::api::{Autostart as AutostartStatus, AutostartApproval, ErrorCode};
use sb_core::autostart::{checked_run_command, needs_rewrite};

use crate::engine::Engine;
use crate::error::EngineError;
use crate::platform::Autostart;

fn failed() -> EngineError {
    ErrorCode::AutostartFailed.into()
}

/// `enabled` = the value exists; an unreadable approval counts as approved (never written by us).
pub fn status(store: &dyn Autostart) -> Result<AutostartStatus, EngineError> {
    let enabled = store.read_own()?.is_some();
    let approval = store.approval().unwrap_or(AutostartApproval::Approved);
    Ok(AutostartStatus { enabled, approval })
}

/// On: write, read back, compare; a failed or mismatched write is deleted and rejects `autostart_failed`.
/// Off: delete (absent already counts as success). `exe` must be the running process's own image path.
pub fn set(
    store: &dyn Autostart,
    enabled: bool,
    exe: &Path,
) -> Result<AutostartStatus, EngineError> {
    if enabled {
        write_verified(store, &checked_run_command(exe)?)?;
    } else {
        store.delete_own().map_err(|_| failed())?;
    }
    status(store).map_err(|_| failed())
}

/// At launch: rewrites an existing value that points elsewhere or lacks the flag. The caller has
/// already checked that `exe` sits in the admin-only install dir. `true` when a rewrite happened.
pub fn repair(store: &dyn Autostart, exe: &Path) -> Result<bool, EngineError> {
    let stale = store
        .read_own()?
        .is_some_and(|value| needs_rewrite(&value, exe));
    if stale {
        write_verified(store, &checked_run_command(exe)?)?;
    }
    Ok(stale)
}

fn write_verified(store: &dyn Autostart, command: &str) -> Result<(), EngineError> {
    let written = store.write_own(command).is_ok();
    let matches = written && matches!(store.read_own(), Ok(Some(back)) if back == command);
    if matches {
        return Ok(());
    }
    tracing::warn!(written, "autostart: Run value write/read-back mismatch");
    // Best effort: a half-written value must not stay behind.
    let _ = store.delete_own();
    Err(failed())
}

impl Engine {
    fn autostart_store(&self) -> Arc<dyn Autostart> {
        self.platform.autostart.clone()
    }

    pub async fn autostart_status(&self) -> Result<AutostartStatus, EngineError> {
        let store = self.autostart_store();
        blocking(move || status(store.as_ref())).await
    }

    pub async fn autostart_set(
        &self,
        enabled: bool,
        exe: PathBuf,
    ) -> Result<AutostartStatus, EngineError> {
        let store = self.autostart_store();
        blocking(move || set(store.as_ref(), enabled, &exe)).await
    }

    pub async fn autostart_repair(&self, exe: PathBuf) -> Result<bool, EngineError> {
        let store = self.autostart_store();
        blocking(move || repair(store.as_ref(), &exe)).await
    }
}

/// Registry calls block briefly: off the runtime threads.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, EngineError> + Send + 'static,
) -> Result<T, EngineError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| EngineError::Internal("autostart task failed"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeAutostart;

    fn exe() -> PathBuf {
        std::env::temp_dir()
            .join("Speed Balancer")
            .join("speedbalancer.exe")
    }

    fn assert_failed(result: Result<AutostartStatus, EngineError>) {
        let err = sb_core::api::AppError::from(result.unwrap_err());
        assert_eq!(err.code, ErrorCode::AutostartFailed);
    }

    #[test]
    fn enable_writes_the_own_command_and_reads_it_back() {
        let fake = FakeAutostart::default();
        let got = set(&fake, true, &exe()).unwrap();
        assert!(got.enabled);
        let value = fake.read_own().unwrap().unwrap();
        assert_eq!(value, sb_core::autostart::run_command(&exe()));
    }

    #[test]
    fn mismatched_read_back_deletes_the_value_and_fails() {
        let fake = FakeAutostart::default();
        fake.set_corrupt_writes(true);
        assert_failed(set(&fake, true, &exe()));
        assert_eq!(fake.read_own().unwrap(), None);
    }

    #[test]
    fn denied_write_fails() {
        let fake = FakeAutostart::default();
        fake.set_fail_writes(true);
        assert_failed(set(&fake, true, &exe()));
        assert_eq!(fake.read_own().unwrap(), None);
    }

    #[test]
    fn exe_path_with_quote_is_rejected_without_writing() {
        let fake = FakeAutostart::default();
        let quoted = std::env::temp_dir().join("a\"b").join("speedbalancer.exe");
        assert_failed(set(&fake, true, &quoted));
        assert_eq!(fake.read_own().unwrap(), None);
    }

    #[test]
    fn disable_on_absent_value_succeeds() {
        let fake = FakeAutostart::default();
        assert!(!set(&fake, false, &exe()).unwrap().enabled);
    }

    #[test]
    fn disable_removes_the_value() {
        let fake = FakeAutostart::default();
        set(&fake, true, &exe()).unwrap();
        assert!(!set(&fake, false, &exe()).unwrap().enabled);
        assert_eq!(fake.read_own().unwrap(), None);
    }

    #[test]
    fn status_reports_windows_approval() {
        let fake = FakeAutostart::default();
        fake.set_approval(AutostartApproval::DisabledInWindows);
        let got = status(&fake).unwrap();
        assert_eq!(got.approval, AutostartApproval::DisabledInWindows);
    }

    #[test]
    fn repair_rewrites_only_a_stale_existing_value() {
        let fake = FakeAutostart::default();
        assert!(!repair(&fake, &exe()).unwrap(), "absent stays absent");
        assert_eq!(fake.read_own().unwrap(), None);
        fake.write_own(r#""C:\old\speedbalancer.exe" --autostart"#)
            .unwrap();
        assert!(repair(&fake, &exe()).unwrap());
        let fixed = sb_core::autostart::run_command(&exe());
        assert_eq!(fake.read_own().unwrap().as_deref(), Some(fixed.as_str()));
        assert!(!repair(&fake, &exe()).unwrap(), "exact match untouched");
    }
}
