//! Torrent items: lookups, pause/resume and the shared state edits. Add, remove and the schedule
//! hold live in `add`, `delete` and `schedule_hold`; T008's `download_*` commands dispatch here.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use librqbit::{Session, TorrentStatsState};
use sb_core::api::{
    AppError, DownloadIdReq, DownloadState, DownloadSummary, ErrorCode, WaitReason,
};

use super::session::handle_for;
use super::status::summary;
use super::{Item, LiveView};
use crate::engine::Engine;
use crate::queue::set_waiting_for;
use crate::store::DownloadRecord;

/// Pause/resume target for a state; `None` → `invalid_state`.
pub fn next_state(state: DownloadState, pause: bool) -> Option<DownloadState> {
    match (state, pause) {
        (DownloadState::Downloading | DownloadState::Seeding | DownloadState::Waiting, true) => {
            Some(DownloadState::Paused)
        }
        (DownloadState::Paused | DownloadState::Error, false) => Some(DownloadState::Downloading),
        _ => None,
    }
}

pub(super) fn internal() -> AppError {
    AppError::new(ErrorCode::Internal)
}

impl Engine {
    pub async fn is_torrent(&self, id: &str) -> bool {
        self.torrent_items_loaded().await;
        self.torrent.items().contains_key(id)
    }

    /// The stored record of a torrent item; `None` for HTTP items and unknown ids.
    pub(crate) async fn torrent_record(&self, id: &str) -> Option<DownloadRecord> {
        self.torrent_items_loaded().await;
        self.torrent.items().get(id).map(|i| i.record.clone())
    }

    pub async fn torrent_summaries(&self) -> Vec<DownloadSummary> {
        self.torrent_items_loaded().await;
        self.torrent.items().values().map(summary).collect()
    }

    /// Torrent items taking a download slot (`maxActiveDownloads`); seeding ones don't.
    pub(crate) async fn torrents_downloading(&self) -> usize {
        self.torrent_items_loaded().await;
        let items = self.torrent.items();
        let downloading = items
            .values()
            .filter(|i| i.record.state == DownloadState::Downloading);
        downloading.count()
    }

    pub async fn torrent_pause(
        self: &Arc<Self>,
        req: &DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        self.torrent_transition(&req.id, true).await
    }

    pub async fn torrent_resume(
        self: &Arc<Self>,
        req: &DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        self.torrent_transition(&req.id, false).await
    }

    pub(super) fn insert_item(&self, record: DownloadRecord) {
        let live = LiveView {
            last_peer: Some(Instant::now()),
            baseline: self.tunnel_rx(),
            ..LiveView::default()
        };
        self.torrent
            .items()
            .insert(record.id.clone(), Item { record, live });
    }

    fn tunnel_rx(&self) -> HashMap<String, u64> {
        self.socks
            .tunnels
            .snapshot()
            .into_iter()
            .map(|(id, t)| (id, t.rx_bytes))
            .collect()
    }

    pub(super) fn torrent_summary(&self, id: &str) -> Result<DownloadSummary, AppError> {
        self.torrent
            .items()
            .get(id)
            .map(summary)
            .ok_or_else(internal)
    }

    /// User pause/resume. A pause ends "Start now"; a resume while the schedule holds the item
    /// lands in `waiting` (the gate releases it when the window opens).
    async fn torrent_transition(
        self: &Arc<Self>,
        id: &str,
        pause: bool,
    ) -> Result<DownloadSummary, AppError> {
        self.torrent_items_loaded().await;
        let (hash, state, start_now) = self
            .torrent
            .items()
            .get(id)
            .and_then(|i| {
                let hash = i.record.torrent.as_ref()?.info_hash.clone();
                Some((hash, i.record.state, i.record.start_now))
            })
            .ok_or(AppError::new(ErrorCode::NotFound))?;
        // Seeding lives in the seeding session: "Stop seeding" (`torrent_seed_stop`) ends it.
        if matches!(state, DownloadState::Seeding | DownloadState::Checking) {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        let mut target = next_state(state, pause).ok_or(AppError::new(ErrorCode::InvalidState))?;
        if !pause && self.schedule_holds(start_now) {
            target = DownloadState::Waiting;
        }
        self.run_in_session(&hash, target == DownloadState::Downloading)
            .await?;
        let record = self
            .set_state_if(id, (target, WaitReason::Schedule), |r| {
                r.start_now &= !pause;
                true
            })
            .ok_or_else(internal)?;
        self.store.save_download(&record).await?;
        self.emit_torrent(id);
        self.torrent_summary(id)
    }

    /// Unpauses or pauses the item's torrent in the download session (started if needed).
    pub(super) async fn run_in_session(
        self: &Arc<Self>,
        hash: &str,
        run: bool,
    ) -> Result<(), AppError> {
        let _swap = self.torrent.swap.read().await;
        let session = self.torrent_session().await?;
        run_torrent(&session, hash, run).await
    }

    /// New state (+ the wait reason, used only for `waiting`) when `edit(record)` (checks under
    /// the lock, may adjust fields) returns true. A (re)start resets the no-peers clock and the
    /// per-channel baseline; leaving the download slot clears the live numbers.
    pub(super) fn set_state_if(
        &self,
        id: &str,
        (state, reason): (DownloadState, WaitReason),
        edit: impl FnOnce(&mut DownloadRecord) -> bool,
    ) -> Option<DownloadRecord> {
        let baseline = self.tunnel_rx();
        let record = {
            let mut items = self.torrent.items();
            let item = items.get_mut(id)?;
            if !edit(&mut item.record) {
                return None;
            }
            set_waiting_for(&mut item.record, state, reason);
            item.record.error = None;
            if state == DownloadState::Downloading {
                item.live.last_peer = Some(Instant::now());
                item.live.looking = false;
                item.live.baseline = baseline;
            }
            item.record.clone()
        };
        if state != DownloadState::Downloading {
            self.stats.clear_download(id);
        }
        Some(record)
    }

    /// Ids and info-hashes of torrent items matching `wanted`.
    pub(super) fn torrent_ids(
        &self,
        wanted: impl Fn(&DownloadRecord) -> bool,
    ) -> Vec<(String, String)> {
        self.torrent
            .items()
            .values()
            .filter(|i| wanted(&i.record))
            .filter_map(|i| {
                let hash = i.record.torrent.as_ref()?.info_hash.clone();
                Some((i.record.id.clone(), hash))
            })
            .collect()
    }

    pub(super) async fn save_and_emit(&self, record: &DownloadRecord) {
        if let Err(e) = self.store.save_download(record).await {
            tracing::warn!(download_id = %record.id, error = %e, "saving torrent state failed");
        }
        self.emit_torrent(&record.id);
    }
}

/// Unpauses (always: that also restarts an errored torrent) or pauses a torrent of `session`.
/// librqbit refuses to pause a paused or errored one: both count as held.
pub(super) async fn run_torrent(
    session: &Arc<Session>,
    hash: &str,
    run: bool,
) -> Result<(), AppError> {
    let handle = handle_for(session, hash).ok_or_else(internal)?;
    let applied = if run {
        session.unpause(&handle).await
    } else if handle.is_paused() || matches!(handle.stats().state, TorrentStatsState::Error) {
        return Ok(());
    } else {
        session.pause(&handle).await
    };
    applied.map_err(|_| internal())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_resume_transitions() {
        use DownloadState::*;
        assert_eq!(next_state(Downloading, true), Some(Paused));
        assert_eq!(next_state(Seeding, true), Some(Paused));
        assert_eq!(next_state(Paused, false), Some(Downloading));
        assert_eq!(next_state(Completed, false), None);
        assert_eq!(next_state(Paused, true), None);
    }
}
