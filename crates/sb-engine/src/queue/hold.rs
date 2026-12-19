//! HTTP side of the schedule gate (FR-044/045) and of data caps (FR-059): hold → `waiting` with
//! progress kept, release → `queued` (the queue applies max active), and "Start now". The cap pass
//! also runs the torrent side (`torrent::hold`).

use sb_core::api::{AppError, DownloadState, DownloadSummary, ErrorCode, WaitReason};

use super::is_running;
use crate::engine::Engine;
use crate::http;
use crate::store::DownloadRecord;

/// The one state setter for gate moves: `waitReason` is set iff the state is `waiting`
/// (`schedule` here; caps use `set_waiting_for`).
pub(crate) fn set_state(rec: &mut DownloadRecord, state: DownloadState) {
    set_waiting_for(rec, state, WaitReason::Schedule);
}

/// The one reason-aware state setter for HTTP and torrent items.
pub(crate) fn set_waiting_for(rec: &mut DownloadRecord, state: DownloadState, reason: WaitReason) {
    rec.state = state;
    rec.wait_reason = (state == DownloadState::Waiting).then_some(reason);
}

/// What a hold takes: queued or running; the schedule spares "Start now" items, a cap does not
/// (no channel could carry them).
fn holdable(rec: &DownloadRecord, reason: WaitReason) -> bool {
    let spared = reason == WaitReason::Schedule && rec.start_now;
    !spared && (rec.state == DownloadState::Queued || is_running(rec.state))
}

pub(crate) fn is_cap_wait(rec: &DownloadRecord) -> bool {
    rec.state == DownloadState::Waiting && rec.wait_reason == Some(WaitReason::DataCap)
}

/// After the job stopped: still held unless it completed, failed or was started now meanwhile
/// (a cap holds "Start now" items too).
fn holdable_after_stop(rec: &DownloadRecord, reason: WaitReason) -> bool {
    reason == WaitReason::DataCap || !rec.start_now
}

impl Engine {
    /// Queued or running HTTP items without `startNow` → `waiting`; returns how many moved.
    pub(crate) async fn hold_http(&self) -> usize {
        let ids: Vec<String> = self
            .queue
            .items()
            .values()
            .filter(|r| holdable(r, WaitReason::Schedule))
            .map(|r| r.id.clone())
            .collect();
        let mut moved = 0;
        for id in ids {
            if self.hold_one(&id, WaitReason::Schedule).await {
                moved += 1;
            }
        }
        moved
    }

    /// Like `download_pause`: waiting first (so the queue can't restart it), stop the job, then
    /// re-check, since the job may have completed, failed or been started now meanwhile.
    async fn hold_one(&self, id: &str, reason: WaitReason) -> bool {
        let mut held = false;
        self.queue.update(id, |r| {
            if holdable(r, reason) {
                set_waiting_for(r, DownloadState::Waiting, reason);
                held = true;
            }
        });
        if !held {
            return false;
        }
        let done = http::stop_job(self, id).await;
        self.stats.clear_download(id);
        self.queue.update(id, |r| {
            let unfinished = r.state == DownloadState::Waiting
                || r.state == DownloadState::Queued
                || is_running(r.state);
            if unfinished && holdable_after_stop(r, reason) {
                set_waiting_for(r, DownloadState::Waiting, reason);
            }
            if let Some(done) = done.filter(|_| unfinished) {
                r.done_ranges = done;
            }
        });
        self.commit_item(id).await;
        true
    }

    /// Items waiting for the schedule → `queued` (cap waits stay); returns how many moved.
    pub(crate) async fn release_http(&self) -> usize {
        let ids: Vec<String> = self
            .queue
            .items()
            .values_mut()
            .filter(|r| r.state == DownloadState::Waiting && !is_cap_wait(r))
            .map(|r| {
                set_state(r, DownloadState::Queued);
                r.id.clone()
            })
            .collect();
        for id in &ids {
            self.commit_item(id).await;
        }
        ids.len()
    }

    /// FR-059: HTTP items whose channels are all capped → `waiting`/`dataCap`; cap waits whose
    /// channels are back → `queued` (or the schedule's `waiting`). Runs after every caps change,
    /// then the same for torrents.
    pub(crate) async fn apply_cap_holds(&self) {
        let items: Vec<(String, bool, bool, Vec<String>)> = self
            .queue
            .items()
            .values()
            .map(|r| {
                let hold = holdable(r, WaitReason::DataCap);
                (r.id.clone(), hold, is_cap_wait(r), r.channel_ids.clone())
            })
            .filter(|(_, hold, waiting, _)| *hold || *waiting)
            .collect();
        let mut released = false;
        for (id, hold, waiting, channels) in items {
            let capped = http::all_capped(self, &channels);
            if hold && capped {
                self.hold_one(&id, WaitReason::DataCap).await;
            } else if waiting && !capped {
                released |= self.release_cap_wait(&id).await;
            }
        }
        if released {
            self.queue.kick();
        }
        self.torrent_cap_holds().await;
    }

    async fn release_cap_wait(&self, id: &str) -> bool {
        let mut moved = false;
        self.queue.update(id, |r| {
            if is_cap_wait(r) {
                set_state(r, self.queue_state(r.start_now));
                moved = true;
            }
        });
        if moved {
            self.commit_item(id).await;
        }
        moved
    }

    /// `queued`, or `waiting` while the schedule holds new and re-queued items.
    pub(crate) fn queue_state(&self, start_now: bool) -> DownloadState {
        if self.schedule_holds(start_now) {
            DownloadState::Waiting
        } else {
            DownloadState::Queued
        }
    }

    /// Queued, waiting or paused → `startNow` + `queued`; the caller kicks the queue.
    pub(crate) async fn http_start_now(&self, id: &str) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        let mut allowed = None;
        self.queue.update(id, |r| {
            let ok = matches!(
                r.state,
                DownloadState::Queued | DownloadState::Waiting | DownloadState::Paused
            );
            if ok {
                r.start_now = true;
                r.error = None;
                set_state(r, DownloadState::Queued);
            }
            allowed = Some(ok);
        });
        match allowed {
            None => Err(AppError::new(ErrorCode::NotFound)),
            Some(false) => Err(AppError::new(ErrorCode::InvalidState)),
            Some(true) => self.commit_item(id).await.ok_or(ErrorCode::NotFound.into()),
        }
    }
}
