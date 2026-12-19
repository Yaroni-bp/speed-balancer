//! Quit (T013): save what running HTTP downloads have flushed, the cap counters (L04) and the
//! statistics (L10: final sample + flush), then stop every engine task.

use sb_core::api::{DownloadKind, DownloadState};

use crate::engine::Engine;
use crate::http;

impl Engine {
    /// Stops each running HTTP job, stores its flushed ranges (the item keeps its running state, so
    /// the next launch queues it again), then `shutdown`. `shutdown` alone would drop unsaved progress.
    pub async fn shutdown_flushed(&self) {
        let running = self.downloads().await.into_iter().filter(|d| {
            d.kind == DownloadKind::Http
                && matches!(d.state, DownloadState::Probing | DownloadState::Downloading)
        });
        for item in running {
            if let Some(done) = http::stop_job(self, &item.id).await {
                self.queue.update(&item.id, |r| r.done_ranges = done);
            }
            self.save_item(&item.id).await;
        }
        self.caps_quit().await;
        self.usage_tick().await;
        self.shutdown();
    }
}
