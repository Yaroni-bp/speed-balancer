//! `download_bulk` (L14, ARCHITECTURE §15.3): applies one action to many items in order. Which
//! items apply and whether files go is decided by `sb_core::bulk` on the engine's own state.

use std::sync::Arc;

use sb_core::api::{
    AppError, BulkAction, BulkFailure, BulkResult, DownloadBulkReq, DownloadIdReq, DownloadState,
    ErrorCode,
};
use sb_core::bulk;

use crate::engine::Engine;
use crate::torrent::DeletePolicy;

/// What happened to one item.
enum Outcome {
    Done,
    Skipped,
    Failed(AppError),
}

/// Tallies outcomes into the contract's result; `codes` = distinct failure codes for the log.
struct Tally {
    result: BulkResult,
    codes: Vec<ErrorCode>,
}

impl Tally {
    fn new() -> Self {
        let result = BulkResult {
            done: 0,
            failed: Vec::new(),
            skipped: 0,
        };
        Self {
            result,
            codes: Vec::new(),
        }
    }

    fn add(&mut self, id: String, outcome: Outcome) {
        match outcome {
            Outcome::Done => self.result.done += 1,
            Outcome::Skipped => self.result.skipped += 1,
            Outcome::Failed(error) => {
                if !self.codes.contains(&error.code) {
                    self.codes.push(error.code);
                }
                self.result.failed.push(BulkFailure { id, error });
            }
        }
    }
}

impl Engine {
    /// Ids in request order, each once; per item the existing pause/resume/remove path.
    pub async fn download_bulk(
        self: &Arc<Self>,
        req: DownloadBulkReq,
    ) -> Result<BulkResult, AppError> {
        let ids = bulk::unique_ids(&req.ids)?;
        self.queue.wait_loaded().await;
        let mut tally = Tally::new();
        for id in ids {
            let outcome = match req.action {
                BulkAction::Remove => self.bulk_remove(&id).await,
                action => self.bulk_state(&id, action).await,
            };
            tally.add(id, outcome);
        }
        let r = &tally.result;
        tracing::info!(action = ?req.action, done = r.done, failed = r.failed.len(),
            skipped = r.skipped, codes = ?tally.codes, "bulk action");
        Ok(tally.result)
    }

    /// The item's current state, from whichever list holds it.
    async fn current(&self, id: &str) -> Option<(DownloadState, Option<i64>)> {
        let rec = match self.torrent_record(id).await {
            Some(rec) => rec,
            None => self.queue.get(id)?,
        };
        Some((rec.state, rec.completed_at))
    }

    /// Pause or resume; a state that changed before the call landed counts as skipped too.
    async fn bulk_state(self: &Arc<Self>, id: &str, action: BulkAction) -> Outcome {
        let Some((state, _)) = self.current(id).await else {
            return Outcome::Failed(AppError::new(ErrorCode::NotFound));
        };
        if !bulk::applies(state, action) {
            return Outcome::Skipped;
        }
        let req = DownloadIdReq { id: id.to_owned() };
        let applied = if action == BulkAction::Pause {
            self.download_pause(req).await
        } else {
            self.download_resume(req).await
        };
        match applied {
            Ok(_) => Outcome::Done,
            Err(e) if e.code == ErrorCode::InvalidState => Outcome::Skipped,
            Err(e) => Outcome::Failed(e),
        }
    }

    async fn bulk_remove(self: &Arc<Self>, id: &str) -> Outcome {
        let removed = if self.is_torrent(id).await {
            self.bulk_remove_torrent(id).await
        } else {
            self.remove_http(id, DeletePolicy::UnfinishedOnly).await
        };
        match removed {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(e),
        }
    }

    /// The torrent path takes the record out of the list first and applies the same delete rule
    /// to that record, so a torrent completing meanwhile keeps its files.
    async fn bulk_remove_torrent(self: &Arc<Self>, id: &str) -> Result<(), AppError> {
        let removed = self.torrent_remove(id, DeletePolicy::UnfinishedOnly).await;
        self.queue.kick();
        removed
    }
}
