//! Schedule gate (L02, ARCHITECTURE §15.6, D20): re-evaluated every 15 s from the wall clock and on
//! every settings edit. Closed → queued/downloading items without `startNow` wait (progress kept);
//! open → they go back to the normal queue. Seeding follows via the seed gate (`seedPause`).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sb_core::api::{AppError, DownloadIdReq, DownloadSummary, Schedule, ScheduleStatus};
use serde::Serialize;

use crate::engine::Engine;
use crate::platform::{EngineEvent, LocalClock};

/// Poll interval (D20): DST, clock changes and sleep/wake need no special cases; FR-044 ≤ 30 s.
const SCHEDULE_TICK: Duration = Duration::from_secs(15);

/// A Windows toast for a gate transition that moved at least one download (FR-045).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleToast {
    /// true = "downloads started", false = "paused until".
    pub opened: bool,
    /// Local minute of day shown in the text: the window stop when opened, else its start.
    pub minute: u16,
}

/// `schedule:changed`: serializes as the bare `ScheduleStatus`; `toast` stays in the core.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScheduleChange {
    #[serde(flatten)]
    pub status: ScheduleStatus,
    #[serde(skip)]
    pub toast: Option<ScheduleToast>,
}

/// Gate state held by `Engine`.
pub(crate) struct ScheduleState {
    status: Mutex<ScheduleStatus>,
    /// One evaluation at a time (ticker vs. settings edit).
    eval: tokio::sync::Mutex<()>,
}

impl ScheduleState {
    pub(crate) fn new(status: ScheduleStatus) -> Self {
        Self {
            status: Mutex::new(status),
            eval: tokio::sync::Mutex::new(()),
        }
    }

    fn status(&self) -> MutexGuard<'_, ScheduleStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Re-evaluates every `SCHEDULE_TICK`; the first evaluation runs in the queue right after loading.
pub(crate) async fn run_ticker(engine: Arc<Engine>) {
    loop {
        tokio::time::sleep(SCHEDULE_TICK).await;
        engine.schedule_evaluate(false).await;
    }
}

impl Engine {
    /// `Bootstrap.scheduleStatus`: the last evaluated status.
    pub fn schedule_status(&self) -> ScheduleStatus {
        *self.schedule.status()
    }

    /// The gate holds a download that is not a "Start now" item while the window is closed.
    pub(crate) fn schedule_holds(&self, start_now: bool) -> bool {
        !start_now && !self.schedule.status().open
    }

    pub(crate) fn schedule_open(&self) -> bool {
        self.schedule.status().open
    }

    /// Recomputes, applies the gate to every download, and emits `schedule:changed` on a
    /// transition or when `edited` (every `settings_update`, so the toolbar never goes stale).
    pub(crate) async fn schedule_evaluate(self: &Arc<Self>, edited: bool) {
        let _one = self.schedule.eval.lock().await;
        let settings = self.settings().schedule;
        let status = compute(self.platform.clock.as_ref(), &settings);
        let before = std::mem::replace(&mut *self.schedule.status(), status);
        let moved = self.apply_gate(status.open).await;
        if !edited && before == status {
            return;
        }
        let flipped = before.open != status.open && moved > 0;
        let minute = if status.open {
            settings.stop_min
        } else {
            settings.start_min
        };
        let toast = flipped.then_some(ScheduleToast {
            opened: status.open,
            minute,
        });
        tracing::info!(open = status.open, moved, "schedule evaluated");
        self.emit(EngineEvent::ScheduleChanged(ScheduleChange {
            status,
            toast,
        }));
    }

    /// Holds or releases both download kinds; returns how many items changed state.
    async fn apply_gate(self: &Arc<Self>, open: bool) -> usize {
        self.torrent_clear_finished_start_now().await;
        let moved = if open {
            self.release_http().await + self.torrent_release().await
        } else {
            self.hold_http().await + self.torrent_hold().await
        };
        self.queue.kick();
        moved
    }

    /// One gate evaluation now (tests drive the fake clock instead of waiting 15 s).
    #[cfg(any(test, feature = "testkit"))]
    pub async fn schedule_tick(self: &Arc<Self>) {
        self.schedule_evaluate(false).await;
    }

    /// "Start now" (FR-045): queued/waiting/paused items ignore the schedule until they complete
    /// or the user pauses them; the queue starts them first, even beyond `maxActiveDownloads`.
    pub async fn download_start_now(
        self: &Arc<Self>,
        req: DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        if self.is_torrent(&req.id).await {
            return self.torrent_start_now(&req.id).await;
        }
        let summary = self.http_start_now(&req.id).await?;
        self.queue.kick();
        Ok(summary)
    }
}

/// The status of `schedule` at the clock's current local minute.
pub(crate) fn compute(clock: &dyn LocalClock, schedule: &Schedule) -> ScheduleStatus {
    sb_core::schedule::status(schedule, clock.now_local(), |l| clock.to_epoch_ms(l))
}
