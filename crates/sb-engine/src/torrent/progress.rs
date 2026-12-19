//! Read-only torrent data for the details drawer (L15): the checked file list and per-file progress.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use librqbit::ManagedTorrent;

use super::inspect::{InspectedTorrent, inspect_bytes};
use super::session::handle_for;
use super::status::live_bps;
use crate::engine::Engine;
use crate::store::DownloadRecord;

/// Live numbers of one torrent in the librqbit session.
pub(crate) struct TorrentProgress {
    /// Verified bytes per non-padding file in index order; `None` once every file is done.
    pub(crate) file_done: Option<Vec<u64>>,
    /// The only torrent moving bytes, so the SOCKS per-channel counts are its own.
    pub(crate) alone: bool,
}

impl Engine {
    /// The record's torrent while it is in the running session (never starts the session).
    async fn live_handle(&self, record: &DownloadRecord) -> Option<Arc<ManagedTorrent>> {
        let hash = &record.torrent.as_ref()?.info_hash;
        let session = self.torrent_session_if_running().await?;
        handle_for(&session, hash)
    }

    /// The checked file list: from the live session metadata, else from the released copy.
    pub(crate) async fn torrent_files(&self, record: &DownloadRecord) -> Option<InspectedTorrent> {
        let hash = &record.torrent.as_ref()?.info_hash;
        let meta = self
            .live_handle(record)
            .await
            .and_then(|h| h.metadata.load_full());
        let live = meta.and_then(|m| inspect_bytes(&m.torrent_bytes).ok());
        match live.filter(|t| &t.info_hash == hash) {
            Some(t) => Some(t),
            None => self.released_torrent(record).await,
        }
    }

    /// `None` when the torrent is not in the session (released after finishing).
    pub(crate) async fn torrent_progress(
        &self,
        record: &DownloadRecord,
    ) -> Option<TorrentProgress> {
        let handle = self.live_handle(record).await?;
        let stats = handle.stats();
        let transferring = self.torrent.transferring.load(Ordering::Relaxed);
        let alone = live_bps(&stats) > 0 && transferring == 1;
        // Padding files are not listed in `DownloadDetails.files`, so they are skipped here too.
        let file_done = match handle.metadata.load_full() {
            Some(meta) if !stats.finished => Some(
                meta.file_infos
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| !f.attrs.padding)
                    .map(|(i, _)| stats.file_progress.get(i).copied().unwrap_or(0))
                    .collect(),
            ),
            _ => None,
        };
        Some(TorrentProgress { file_done, alone })
    }
}
