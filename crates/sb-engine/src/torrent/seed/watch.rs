//! Leaving the seeding session: the file watcher (stamps + `changed` flags, every 5 s), "Stop
//! seeding" and the failed check. Every path deletes the torrent from the seeding session
//! (its files stay) and drops the plan, so no handle can be opened for it again.

use std::sync::Arc;

use librqbit::api::TorrentIdOrHash;
use sb_core::api::{
    AppError, DownloadIdReq, DownloadNotice, DownloadState, DownloadSummary, ErrorCode,
};

use super::super::session::info_hash_id;
use super::super::status::summary;
use crate::engine::Engine;
use crate::http::run_blocking;

/// Why an item leaves seeding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leave {
    /// "Stop seeding": plain `completed`.
    Stopped,
    /// The check did not pass: `completed` + error `files_changed`.
    CheckFailed,
    /// The watcher saw a change: `completed` + notice `filesChangedSeedingStopped`.
    Changed,
}

impl Engine {
    /// "Stop seeding": `seeding`/`checking` → `completed`, `seedWanted` cleared.
    pub async fn torrent_seed_stop(
        self: &Arc<Self>,
        req: &DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        let record = self
            .torrent_record(&req.id)
            .await
            .ok_or(AppError::new(ErrorCode::NotFound))?;
        if !matches!(
            record.state,
            DownloadState::Seeding | DownloadState::Checking
        ) {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        self.seed_leave(&req.id, Leave::Stopped).await;
        self.torrent
            .items()
            .get(&req.id)
            .map(summary)
            .ok_or(AppError::new(ErrorCode::NotFound))
    }

    /// Takes the torrent out of the seeding session and drops its plan (remove, stop, failure).
    pub(in crate::torrent) async fn seed_detach(&self, info_hash: &str) {
        if let (Some(session), Some(id20)) = (
            self.seed_session_if_running().await,
            info_hash_id(info_hash),
        ) && session.get(TorrentIdOrHash::Hash(id20)).is_some()
            && session
                .delete(TorrentIdOrHash::Hash(id20), false)
                .await
                .is_err()
        {
            tracing::warn!(info_hash = %info_hash, "seeding torrent not released");
        }
        self.torrent.seed.plans.remove(info_hash);
    }

    pub(super) async fn seed_leave(&self, id: &str, why: Leave) {
        let hash = self
            .torrent
            .items()
            .get(id)
            .and_then(|i| Some(i.record.torrent.as_ref()?.info_hash.clone()));
        if let Some(hash) = hash {
            self.seed_detach(&hash).await;
        }
        self.stats.clear_download(id);
        self.seed_update(id, |item| {
            item.record.state = DownloadState::Completed;
            item.record.error =
                (why == Leave::CheckFailed).then(|| AppError::new(ErrorCode::FilesChanged));
            item.record.notice =
                (why == Leave::Changed).then_some(DownloadNotice::FilesChangedSeedingStopped);
            if let Some(t) = item.record.torrent.as_mut() {
                t.seed_wanted = false;
                t.seed_stamps.clear();
            }
            item.live.seed_pause = None;
            item.live.up_bps = 0;
        })
        .await;
        tracing::info!(download_id = %id, reason = ?why, "seeding stopped");
    }

    /// Re-stamps every planned file of each seeding item off the runtime; a mismatch, a missing
    /// file or a tripped `changed` flag stops that item.
    pub(super) async fn seed_watch(&self) {
        let seeding: Vec<(String, String)> = self
            .torrent
            .items()
            .values()
            .filter(|i| i.record.state == DownloadState::Seeding)
            .filter_map(|i| {
                Some((
                    i.record.id.clone(),
                    i.record.torrent.as_ref()?.info_hash.clone(),
                ))
            })
            .collect();
        for (id, hash) in seeding {
            let Some(plan) = self.torrent.seed.plans.get(&hash) else {
                self.seed_leave(&id, Leave::Changed).await;
                continue;
            };
            let net = self.platform.net.clone();
            let check = move || Ok(!plan.changed() && plan.files_unchanged(net.as_ref()));
            if !run_blocking(check).await.unwrap_or(false) {
                self.seed_leave(&id, Leave::Changed).await;
            }
        }
    }
}
