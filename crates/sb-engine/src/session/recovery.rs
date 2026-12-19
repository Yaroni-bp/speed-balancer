//! Crash recovery (FR-020, D7): read-only leftover check at launch and after a lost helper. Admin-only
//! leftovers become a restore-needed state; only the user's `network_restore` runs the elevated restore.

use sb_core::api::{AppError, AppNotice, ErrorCode, NetworkRestoreRes};

use crate::engine::Engine;
use crate::platform::{EngineEvent, LeftoverStatus};

impl Engine {
    /// Runs before `Engine::start` (before channels and downloads): notices for `app_bootstrap`. Never elevates.
    pub async fn recover_at_launch(&self) -> Vec<AppNotice> {
        self.check_leftovers().await.into_iter().collect()
    }

    /// Admin-only leftovers are waiting for the user's Restore (banner stays, System-wide is blocked).
    pub fn restore_needed(&self) -> bool {
        self.session.core().restore_needed
    }

    /// User-initiated restore (banner or Settings action): the only `SystemMode::restore` call site.
    pub async fn network_restore(&self) -> Result<NetworkRestoreRes, AppError> {
        self.restore_allowed()?;
        let _op = self.session.op.lock().await;
        // Again under `op`: a start claimed while waiting for the lock is seen (qa/security-T010 Nit).
        self.restore_allowed()?;
        let restored = self.platform.system.restore().await?;
        self.session.core().restore_needed = false;
        Ok(NetworkRestoreRes { restored })
    }

    /// No restore while a session starts, stops or runs System-wide.
    fn restore_allowed(&self) -> Result<(), AppError> {
        let core = self.session.core();
        if core.busy() {
            return Err(AppError::new(ErrorCode::SessionBusy));
        }
        if core.system_running() {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        Ok(())
    }

    /// The helper stopped answering (no `pong` for 6 s, e.g. after sleep): `error` with `helper_lost`,
    /// then the leftover check and its notice. Called by the platform's pipe client; never elevates.
    pub async fn on_helper_lost(&self) {
        let lost = {
            let mut core = self.session.core();
            let lost = core.system_running();
            if lost {
                core.set_error(AppError::new(ErrorCode::HelperLost));
            }
            lost
        };
        if !lost {
            return;
        }
        self.set_combining(false);
        self.publish();
        self.raise_leftover_notice().await;
    }

    /// After a System-wide failure the network may still be changed: the read-only check turns
    /// admin-only leftovers into `restore_needed` + the Restore banner. Never elevates.
    pub(super) async fn raise_leftover_notice(&self) {
        if let Some(notice) = self.check_leftovers().await {
            self.emit(EngineEvent::Notice(notice));
        }
    }

    async fn check_leftovers(&self) -> Option<AppNotice> {
        match self.platform.system.leftover_check().await {
            LeftoverStatus::Clean => None,
            LeftoverStatus::NothingLeft => Some(AppNotice::NetworkRestoredAfterCrash),
            LeftoverStatus::RestoreNeeded => {
                self.session.core().restore_needed = true;
                Some(AppNotice::NetworkRestoreNeeded)
            }
        }
    }
}
