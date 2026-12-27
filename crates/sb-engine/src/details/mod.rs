//! Details drawer (L15, ARCHITECTURE §15.2): `download_details` and the focused item's live data.
//! The source URL goes to the local UI only; nothing here logs it.

mod http;
mod torrent;

use sb_core::api::{
    AppError, DownloadDetails, DownloadFocusLive, DownloadFocusReq, DownloadIdReq, DownloadSource,
    ErrorCode,
};
use sb_core::segment::longest_ranges;

use crate::engine::Engine;

impl Engine {
    /// Static drawer data; unknown id → `not_found`.
    pub async fn download_details(&self, req: DownloadIdReq) -> Result<DownloadDetails, AppError> {
        if let Some(record) = self.torrent_record(&req.id).await {
            return Ok(torrent::details(self, &record).await);
        }
        let record = self.queue.get(&req.id).ok_or(ErrorCode::NotFound)?;
        let ranged = record.single_channel_reason.is_none();
        Ok(DownloadDetails {
            id: record.id,
            source: DownloadSource::Url { url: record.url },
            files: None,
            done_ranges: ranged.then(|| longest_ranges(record.done_ranges)),
        })
    }

    /// Sets (or with `null` clears) the one item whose live data rides on `stats:tick`.
    pub async fn download_focus(&self, req: DownloadFocusReq) -> Result<(), AppError> {
        if let Some(id) = &req.id {
            let known = self.is_torrent(id).await || self.queue.get(id).is_some();
            if !known {
                return Err(ErrorCode::NotFound.into());
            }
        }
        self.stats.set_focus(req.id);
        Ok(())
    }

    /// The focused item's live data for one tick; `None` once the item is gone (removed).
    pub(crate) async fn focus_live(&self, id: &str) -> Option<DownloadFocusLive> {
        if let Some(record) = self.torrent_record(id).await {
            return Some(torrent::focus(self, &record).await);
        }
        self.queue.get(id)?;
        Some(DownloadFocusLive {
            id: id.to_owned(),
            segments: http::segments(self, id),
            peers_by_channel: None,
            file_done_bytes: None,
        })
    }
}
