//! The one HTTP removal sequence, shared by `download_remove` and bulk remove.

use std::path::PathBuf;
use std::sync::Arc;

use sb_core::api::{AppError, DownloadRemoved, DownloadState, ErrorCode};

use super::is_running;
use crate::engine::Engine;
use crate::http::{self, PART_EXT, delete_inside, final_path, is_own_file, run_blocking};
use crate::platform::{EngineEvent, NetPlatform};
use crate::store::DownloadRecord;
use crate::torrent::DeletePolicy;

/// Only the item's own files, only inside its `saveDir`: the part while unfinished, the final file
/// once completed and only while its identity still matches (it may have been moved or replaced).
async fn delete_files(rec: &DownloadRecord, net: Arc<dyn NetPlatform>) -> Result<(), AppError> {
    let dir = PathBuf::from(&rec.save_dir);
    let completed = rec.state == DownloadState::Completed;
    let part =
        (!completed && rec.part_path.ends_with(PART_EXT)).then(|| PathBuf::from(&rec.part_path));
    let done = completed.then(|| final_path(&dir, &rec.file_name));
    let (id, file_id) = (rec.id.clone(), rec.file_id);
    run_blocking(move || {
        if let Some(part) = part {
            delete_inside(&part, &dir)?;
        }
        if let Some(path) = done {
            if is_own_file(&path, file_id, net.as_ref()) {
                delete_inside(&path, &dir)?;
            } else {
                tracing::warn!(download_id = %id, "file kept: missing or no longer the item's");
            }
        }
        Ok(())
    })
    .await?;
    Ok(())
}

impl Engine {
    /// Cancel and remove in one: the record leaves the list under the queue lock and `policy` reads
    /// exactly that record, so an item that completed before this point keeps its file under bulk.
    /// The store record goes before any file, so a failed store write never orphans a record.
    pub(super) async fn remove_http(&self, id: &str, policy: DeletePolicy) -> Result<(), AppError> {
        let rec = self.queue.items().remove(id).ok_or(ErrorCode::NotFound)?;
        let delete = policy.allows(&rec);
        // A job finishing now renames the part away first, so its final file survives.
        http::stop_job(self, id).await;
        self.stats.clear_download(id);
        if let Err(err) = self.store.remove_download(id).await {
            self.put_back(rec);
            return Err(err.into());
        }
        if delete && let Err(err) = delete_files(&rec, self.platform.net.clone()).await {
            // The record already left the store: saved again so the kept item survives a restart.
            self.put_back(rec);
            self.save_item(id).await;
            return Err(err);
        }
        self.http.drop_ctx(id);
        self.emit(EngineEvent::DownloadRemoved(DownloadRemoved {
            id: id.to_owned(),
        }));
        self.queue.kick();
        Ok(())
    }

    /// An item whose removal failed returns to the list; a stopped download stays paused.
    fn put_back(&self, mut rec: DownloadRecord) {
        if is_running(rec.state) {
            rec.state = DownloadState::Paused;
        }
        self.queue.items().insert(rec.id.clone(), rec);
    }
}
