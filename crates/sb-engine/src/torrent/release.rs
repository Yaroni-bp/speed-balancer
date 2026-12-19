//! Releasing a finished torrent. librqbit keeps every file of a torrent open with write access
//! while it is in the session (paused too, and reopened at launch), which makes Windows refuse
//! other programs that open with read-only sharing. So a finished item leaves the session; a
//! copy of its checked `.torrent` stays in `torrents/` so `deleteFiles` still knows its files.

use std::path::PathBuf;
use std::sync::Arc;

use librqbit::api::TorrentIdOrHash;
use librqbit::{ManagedTorrent, Session};
use sb_core::api::DownloadState;

use super::delete::listed_files;
use super::inspect::{InspectedTorrent, inspect_bytes};
use super::session::{TORRENTS_DIR, handle_for, info_hash_id};
use crate::engine::Engine;
use crate::store::DownloadRecord;

/// `true` for states whose files must not be held by the download session.
pub(super) fn is_finished(state: DownloadState) -> bool {
    matches!(
        state,
        DownloadState::Completed | DownloadState::Seeding | DownloadState::Checking
    )
}

impl Engine {
    /// `torrents/sb-<info hash>.torrent`; the name is rebuilt from the parsed hash, never taken
    /// from the store as is. `None` for a malformed hash.
    fn torrent_copy_path(&self, info_hash: &str) -> Option<PathBuf> {
        let id = info_hash_id(info_hash)?;
        let name = format!("sb-{}.torrent", id.as_string());
        Some(self.store.dir().join(TORRENTS_DIR).join(name))
    }

    /// Keeps the copy, then removes the torrent from the session (its files stay on disk),
    /// which closes every handle librqbit had on them.
    pub(super) async fn release_torrent(&self, session: &Session, handle: &ManagedTorrent) {
        let hash = handle.info_hash().as_string();
        if let (Some(meta), Some(path)) =
            (handle.metadata.load_full(), self.torrent_copy_path(&hash))
            && let Err(e) = tokio::fs::write(&path, &meta.torrent_bytes).await
        {
            tracing::warn!(info_hash = %hash, kind = ?e.kind(), "torrent copy not written");
        }
        let removed = session.delete(TorrentIdOrHash::Hash(handle.info_hash()), false);
        if removed.await.is_err() {
            tracing::warn!(info_hash = %hash, "finished torrent not released");
        }
    }

    /// Own files of a released item from its copy, re-checked by inspect; none without a copy.
    pub(super) async fn released_files(&self, record: &DownloadRecord) -> Vec<PathBuf> {
        let Some(t) = self.released_torrent(record).await else {
            return Vec::new();
        };
        let output = PathBuf::from(&record.part_path);
        listed_files(t.files.iter().map(|f| f.path.as_str()), &output)
    }

    /// The released item's copy, re-checked by inspect and matched to the record's hash.
    pub(super) async fn released_torrent(
        &self,
        record: &DownloadRecord,
    ) -> Option<InspectedTorrent> {
        let hash = record.torrent.as_ref()?.info_hash.as_str();
        let bytes = tokio::fs::read(self.torrent_copy_path(hash)?).await.ok()?;
        inspect_bytes(&bytes).ok().filter(|t| t.info_hash == hash)
    }

    pub(super) async fn remove_torrent_copy(&self, info_hash: &str) {
        if let Some(path) = self.torrent_copy_path(info_hash) {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    /// Items finished before this release mechanism existed are still in the download session:
    /// release them now. Then `seedWanted` items start seeding again (check first, FR-038);
    /// the others in `seeding`/`checking` become `completed`.
    pub(super) async fn release_finished_at_launch(self: &Arc<Self>, session: &Session) {
        let finished: Vec<(String, String, bool)> = self
            .torrent
            .items()
            .values()
            .filter(|i| is_finished(i.record.state))
            .filter_map(|i| {
                let t = i.record.torrent.as_ref()?;
                Some((i.record.id.clone(), t.info_hash.clone(), t.seed_wanted))
            })
            .collect();
        for (id, hash, seed_wanted) in finished {
            if let Some(handle) = handle_for(session, &hash) {
                self.release_torrent(session, &handle).await;
            }
            if seed_wanted {
                self.seed_auto(&id).await;
            } else {
                self.complete_item(&id, None).await;
            }
        }
    }

    /// Sets `completed` (with `completed_at` when given) and saves; no-op for a completed item
    /// without a new time.
    pub(super) async fn complete_item(&self, id: &str, completed_at: Option<i64>) {
        let record = {
            let mut items = self.torrent.items();
            let Some(item) = items.get_mut(id) else {
                return;
            };
            if item.record.state == DownloadState::Completed && completed_at.is_none() {
                return;
            }
            item.record.state = DownloadState::Completed;
            if completed_at.is_some() {
                item.record.completed_at = completed_at;
            }
            item.record.clone()
        };
        self.stats.clear_download(id);
        if let Err(e) = self.store.save_download(&record).await {
            tracing::warn!(download_id = %id, error = %e, "saving torrent state failed");
        }
        self.emit_torrent(id);
    }
}
