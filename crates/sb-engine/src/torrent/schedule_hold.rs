//! Schedule hold and release for torrent items, and "Start now" (FR-045).

use std::sync::Arc;

use sb_core::api::{AppError, DownloadState, DownloadSummary, ErrorCode, WaitReason};

use crate::engine::Engine;
use crate::queue::is_cap_wait;
use crate::store::DownloadRecord;

impl Engine {
    /// Schedule closed: downloading torrents without `startNow` → `waiting` (pieces kept), and
    /// every waiting torrent paused in librqbit. Seeding and checking items are never touched.
    pub(crate) async fn torrent_hold(self: &Arc<Self>) -> usize {
        let holdable = |r: &DownloadRecord| r.state == DownloadState::Downloading && !r.start_now;
        let mut moved = 0;
        for (id, _) in self.torrent_ids(holdable) {
            let to = (DownloadState::Waiting, WaitReason::Schedule);
            let held = self.set_state_if(&id, to, |r| holdable(r));
            if let Some(record) = held {
                self.save_and_emit(&record).await;
                moved += 1;
            }
        }
        for (id, hash) in self.torrent_ids(|r| r.state == DownloadState::Waiting) {
            if self.run_in_session(&hash, false).await.is_err() {
                tracing::warn!(download_id = %id, "schedule hold not applied");
            }
        }
        moved
    }

    /// Schedule open: waiting torrents unpause → `downloading` (torrents take no queue slot);
    /// `dataCap` waits stay (only the cap pass releases them).
    pub(crate) async fn torrent_release(self: &Arc<Self>) -> usize {
        let waiting = |r: &DownloadRecord| r.state == DownloadState::Waiting && !is_cap_wait(r);
        let to = (DownloadState::Downloading, WaitReason::Schedule);
        let mut moved = 0;
        for (id, hash) in self.torrent_ids(waiting) {
            let released = self.set_state_if(&id, to, |r| waiting(r));
            let Some(record) = released else {
                continue;
            };
            self.save_and_emit(&record).await;
            moved += 1;
            if self.run_in_session(&hash, true).await.is_err() {
                tracing::warn!(download_id = %id, "schedule release not applied");
            }
            // A user pause that landed meanwhile wins.
            let now = self.torrent.items().get(&id).map(|i| i.record.state);
            if now != Some(DownloadState::Downloading) {
                let _ = self.run_in_session(&hash, false).await;
            }
        }
        moved
    }

    /// "Start now" for a paused or waiting torrent: unpause → `downloading`, schedule ignored.
    pub(crate) async fn torrent_start_now(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<DownloadSummary, AppError> {
        let startable =
            |r: &DownloadRecord| matches!(r.state, DownloadState::Paused | DownloadState::Waiting);
        let invalid = || AppError::new(ErrorCode::InvalidState);
        let to = (DownloadState::Downloading, WaitReason::Schedule);
        let (_, hash) = self
            .torrent_ids(|r| r.id == id && startable(r))
            .pop()
            .ok_or_else(invalid)?;
        self.run_in_session(&hash, true).await?;
        let record = self
            .set_state_if(id, to, |r| {
                let ok = startable(r);
                r.start_now |= ok;
                ok
            })
            .ok_or_else(invalid)?;
        self.save_and_emit(&record).await;
        self.torrent_summary(id)
    }

    /// "Start now" ends with completion (FR-045); torrents finish in `release`, so the gate tick tidies.
    pub(crate) async fn torrent_clear_finished_start_now(&self) {
        self.torrent_items_loaded().await;
        let done: Vec<DownloadRecord> = self
            .torrent
            .items()
            .values_mut()
            .filter(|i| i.record.start_now && super::release::is_finished(i.record.state))
            .map(|i| {
                i.record.start_now = false;
                i.record.clone()
            })
            .collect();
        for record in done {
            self.save_and_emit(&record).await;
        }
    }
}
