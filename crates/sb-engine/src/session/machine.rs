//! Session state machine: `off → starting → active ⇄ paused → stopping → off`, any → `error` (ARCHITECTURE §6).

use std::time::Instant;

use sb_core::api::{
    AppError, Balancing, ErrorCode, Session, SessionBalancingReq, SessionMode, SessionStartReq,
    SessionState as Phase,
};
use sb_core::channel::Eligibility;
use sb_core::ipc::ChannelSpec;

use crate::engine::{Engine, now_ms};
use crate::platform::EngineEvent;
use crate::store::SettingsFile;

/// System-wide balances only with at least this many eligible channels; fewer → `paused` (FR-019 CR-2).
pub(super) const MIN_BALANCED: usize = 2;

/// The controller's own part of `Session`; mode/balancing defaults and channels come from settings and registry.
#[derive(Debug)]
pub(super) struct Core {
    /// Mode of the running (or last attempted) session.
    pub(super) mode: SessionMode,
    pub(super) phase: Phase,
    pub(super) error: Option<AppError>,
    pub(super) started_at: Option<i64>,
    /// Channel set last accepted by the helper (System-wide only).
    pub(super) sent_specs: Vec<ChannelSpec>,
    /// Last channel set the helper rejected and when; identical resends are spaced out.
    pub(super) rejected_specs: Option<(Vec<ChannelSpec>, Instant)>,
    /// Admin-only leftovers found; System-wide is blocked until `network_restore` succeeds.
    pub(super) restore_needed: bool,
    last_emitted: Option<Session>,
}

impl Core {
    pub(super) fn at_launch(mode: SessionMode, active: bool) -> Self {
        let (phase, started_at) = if active {
            (Phase::Active, Some(now_ms()))
        } else {
            (Phase::Off, None)
        };
        Self {
            mode,
            phase,
            error: None,
            started_at,
            sent_specs: Vec::new(),
            rejected_specs: None,
            restore_needed: false,
            last_emitted: None,
        }
    }

    pub(super) fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Active | Phase::Paused)
    }

    pub(super) fn system_running(&self) -> bool {
        self.mode == SessionMode::SystemWide && self.is_running()
    }

    /// System-wide is anything but off, or its leftovers wait for Restore: no incoming peers (FR-078).
    pub(super) fn blocks_incoming(&self) -> bool {
        let system = self.mode == SessionMode::SystemWide && self.phase != Phase::Off;
        system || self.restore_needed
    }

    pub(super) fn busy(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Stopping)
    }

    pub(super) fn set_off(&mut self) {
        self.phase = Phase::Off;
        self.error = None;
        self.started_at = None;
        self.sent_specs.clear();
        self.rejected_specs = None;
    }

    pub(super) fn set_error(&mut self, error: AppError) {
        self.set_off();
        self.phase = Phase::Error;
        self.error = Some(error);
    }

    pub(super) fn set_running(&mut self, healthy: usize) {
        let balanced = self.mode == SessionMode::AppOnly || healthy >= MIN_BALANCED;
        self.phase = if balanced {
            Phase::Active
        } else {
            Phase::Paused
        };
    }

    /// `Ok(true)` = already running in that mode (idempotent start).
    fn claim_start(&mut self, req: &SessionStartReq, vpn_active: bool) -> Result<bool, AppError> {
        if self.busy() {
            return Err(AppError::new(ErrorCode::SessionBusy));
        }
        if self.is_running() {
            if self.mode == req.mode {
                return Ok(true);
            }
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        if req.mode == SessionMode::SystemWide {
            if self.restore_needed {
                return Err(AppError::new(ErrorCode::InvalidState));
            }
            if vpn_active && !req.confirm_vpn {
                return Err(AppError::new(ErrorCode::VpnConfirmRequired));
            }
        }
        self.mode = req.mode;
        self.error = None;
        match req.mode {
            SessionMode::AppOnly => self.start_now(),
            SessionMode::SystemWide => self.phase = Phase::Starting,
        }
        Ok(false)
    }

    /// Running System-wide waits for the helper; anything else is off at once.
    fn claim_stop(&mut self) -> Result<StopKind, AppError> {
        if self.busy() {
            return Err(AppError::new(ErrorCode::SessionBusy));
        }
        if self.system_running() {
            self.phase = Phase::Stopping;
            return Ok(StopKind::System);
        }
        let after_error = self.phase == Phase::Error && self.mode == SessionMode::SystemWide;
        self.set_off();
        Ok(if after_error {
            StopKind::AfterSystemError
        } else {
            StopKind::Local
        })
    }

    pub(super) fn start_now(&mut self) {
        self.phase = Phase::Active;
        self.started_at = Some(now_ms());
    }

    fn dto(&self, settings_mode: SessionMode, balancing: Balancing, live: Live) -> Session {
        let mode = match self.phase {
            Phase::Off => settings_mode,
            _ => self.mode,
        };
        Session {
            mode,
            balancing,
            state: self.phase,
            active_channel_ids: live.eligibility.ids,
            vpn_active: live.vpn_active,
            error: self.error.clone(),
            started_at: self.started_at,
            using_backup: live.eligibility.using_backup,
            no_main_channel: live.eligibility.no_main,
        }
    }
}

/// How `session_stop` ends the session.
enum StopKind {
    /// App-only or already off: nothing outside the app to undo.
    Local,
    System,
    /// The helper failed or was lost; a stop is still sent in case it lingers.
    AfterSystemError,
}

/// What the registry says right now.
struct Live {
    eligibility: Eligibility,
    vpn_active: bool,
}

impl Engine {
    /// Current session (also part of `app_bootstrap`).
    pub fn session(&self) -> Session {
        let live = self.live();
        let (mode, balancing) = {
            let file = self.settings_file();
            (file.settings.mode, file.settings.balancing)
        };
        self.session.core().dto(mode, balancing, live)
    }

    /// Starts App-only right away, or System-wide through the helper (one UAC prompt).
    pub async fn session_start(&self, req: SessionStartReq) -> Result<Session, AppError> {
        let already = self.session.core().claim_start(&req, self.vpn_active())?;
        if already {
            return Ok(self.session());
        }
        self.save_session_prefs(Some(req.mode), req.mode == SessionMode::AppOnly)
            .await;
        if req.mode == SessionMode::SystemWide {
            self.publish();
            self.start_system().await?;
        }
        self.set_combining(true);
        self.stats.reset_received();
        Ok(self.publish())
    }

    /// App-only stops right away; System-wide waits for the helper's restore (≤ the stop timeout).
    pub async fn session_stop(&self) -> Result<Session, AppError> {
        let kind = self.session.core().claim_stop()?;
        self.set_combining(false);
        self.save_session_prefs(None, false).await;
        match kind {
            StopKind::System => {
                self.publish();
                self.stop_system().await?;
            }
            StopKind::AfterSystemError => self.stop_system_best_effort().await,
            StopKind::Local => {}
        }
        Ok(self.publish())
    }

    /// Saves the System-wide rule (also while off) and, when System-wide runs, applies it to new flows.
    pub async fn session_set_balancing(
        &self,
        req: SessionBalancingReq,
    ) -> Result<Session, AppError> {
        let _op = self.session.op.lock().await;
        self.edit_settings(|file| file.settings.balancing = req.balancing)
            .await;
        if self.session.core().system_running() {
            self.platform
                .system
                .set_balancing(req.balancing)
                .await
                .map_err(AppError::from)?;
        }
        Ok(self.publish())
    }

    /// Watcher step: helper `update` on a changed channel set, `paused` below 2 healthy, `session:changed`.
    pub(super) async fn session_sync(&self) {
        let _op = self.session.op.lock().await;
        if self.session.core().system_running() {
            self.sync_system().await;
        }
        self.publish();
    }

    /// Emits `session:changed` when the DTO differs from the last one sent; returns the current DTO.
    pub(super) fn publish(&self) -> Session {
        let session = self.session();
        let changed = {
            let mut core = self.session.core();
            let changed = core.last_emitted.as_ref() != Some(&session);
            core.last_emitted = Some(session.clone());
            changed
        };
        if changed {
            self.emit(EngineEvent::SessionChanged(session.clone()));
        }
        session
    }

    /// The latest eligible set (FR-055) plus the VPN flag, from one registry read.
    fn live(&self) -> Live {
        let reg = self.channels.registry();
        Live {
            eligibility: reg.eligibility().clone(),
            vpn_active: reg.vpn_active(),
        }
    }

    /// Mode (when given) and the remembered on/off state, saved in one write.
    async fn save_session_prefs(&self, mode: Option<SessionMode>, was_active: bool) {
        self.edit_settings(|file| {
            if let Some(mode) = mode {
                file.settings.mode = mode;
            }
            file.session_was_active = was_active;
        })
        .await;
    }

    /// One edit through the settings writer; `settings:changed` only when the contract part changed.
    async fn edit_settings(&self, edit: impl FnOnce(&mut SettingsFile)) {
        let written = self.write_settings(|file| {
            edit(file);
            Ok(())
        });
        let Ok(written) = written.await else {
            return;
        };
        if let Err(e) = &written.saved {
            tracing::warn!(error = %e, "saving session settings failed");
        }
        if written.after.settings != written.before.settings {
            self.emit(EngineEvent::SettingsChanged(written.after.settings));
        }
    }
}
