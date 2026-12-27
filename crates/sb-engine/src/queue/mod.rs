//! Download list and queue: records live in memory (saved per item), at most `maxActiveDownloads`
//! items run, the rest wait as `queued` in the order they were added.

mod bulk;
mod commands;
mod hold;
mod record;
mod remove;

pub(crate) use commands::{check_save_dir, check_save_dir_sync};
pub(crate) use hold::{is_cap_wait, set_state, set_waiting_for};
pub(crate) use record::{NewItem, new_record};

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use sb_core::api::{Categories, DownloadKind, DownloadState, DownloadSummary};
use tokio::sync::Notify;

use crate::engine::Engine;
use crate::http;
use crate::net::lock;
use crate::platform::EngineEvent;
use crate::store::DownloadRecord;

/// Fallback re-check (e.g. after `maxActiveDownloads` changed); every queue change kicks at once.
const SCHEDULE_POLL: Duration = Duration::from_secs(1);

/// Queue state held by `Engine`.
#[derive(Default)]
pub(crate) struct QueueState {
    items: Mutex<BTreeMap<String, DownloadRecord>>,
    /// Serializes save + emit so the newest record is always the one on disk.
    commit: tokio::sync::Mutex<()>,
    kick: Notify,
    loaded: AtomicBool,
    loaded_signal: Notify,
}

fn is_running(state: DownloadState) -> bool {
    matches!(state, DownloadState::Probing | DownloadState::Downloading)
}

impl QueueState {
    fn items(&self) -> MutexGuard<'_, BTreeMap<String, DownloadRecord>> {
        lock(&self.items)
    }

    pub(crate) fn get(&self, id: &str) -> Option<DownloadRecord> {
        self.items().get(id).cloned()
    }

    /// Changes a record in memory; save it with `Engine::save_item` / `commit_item`.
    pub(crate) fn update(&self, id: &str, f: impl FnOnce(&mut DownloadRecord)) {
        if let Some(rec) = self.items().get_mut(id) {
            f(rec);
        }
    }

    /// Re-runs the scheduler now.
    pub(crate) fn kick(&self) {
        self.kick.notify_one();
    }

    /// Commands wait until the saved list is loaded at start.
    async fn wait_loaded(&self) {
        let mut signal = pin!(self.loaded_signal.notified());
        signal.as_mut().enable();
        if self.loaded.load(Ordering::Acquire) {
            return;
        }
        signal.await;
    }

    /// Saved HTTP items (torrent items live in `torrent`); ones that were running when the app
    /// quit go back to the queue.
    fn load(&self, records: Vec<DownloadRecord>, lists: &Categories) {
        let mut items = self.items();
        for mut rec in records.into_iter().filter(|r| r.kind == DownloadKind::Http) {
            if is_running(rec.state) {
                rec.state = DownloadState::Queued;
            }
            rec.derive_category(lists);
            items.entry(rec.id.clone()).or_insert(rec);
        }
        drop(items);
        self.loaded.store(true, Ordering::Release);
        self.loaded_signal.notify_waiters();
    }

    /// Marks queued HTTP items `probing` and returns them: "Start now" items first and always
    /// (FR-045), then the oldest others while fewer than `max` run (`busy` = slots taken by
    /// torrents) and the schedule is `open`.
    fn take_startable(&self, max: usize, busy: usize, open: bool) -> Vec<String> {
        let mut items = self.items();
        let running = busy + items.values().filter(|r| is_running(r.state)).count();
        let mut queued: Vec<&mut DownloadRecord> = items
            .values_mut()
            .filter(|r| r.state == DownloadState::Queued && r.kind == DownloadKind::Http)
            .filter(|r| open || r.start_now)
            .collect();
        queued.sort_by_key(|r| (!r.start_now, r.added_at));
        let mut free = max.saturating_sub(running);
        let mut started = Vec::new();
        for r in queued {
            if !r.start_now && free == 0 {
                break;
            }
            free = free.saturating_sub(1);
            r.state = DownloadState::Probing;
            started.push(r.id.clone());
        }
        started
    }
}

/// The UI view of a record.
pub(crate) fn summary(rec: &DownloadRecord) -> DownloadSummary {
    DownloadSummary {
        id: rec.id.clone(),
        kind: rec.kind,
        name: rec.file_name.clone(),
        save_dir: rec.save_dir.clone(),
        size_bytes: rec.size_bytes,
        done_bytes: rec.done_ranges.iter().map(|[a, b]| b - a).sum(),
        state: rec.state,
        channel_ids: rec.channel_ids.clone(),
        single_channel_reason: rec.single_channel_reason,
        notice: rec.notice,
        error: rec.error.clone(),
        torrent: None,
        added_at: rec.added_at,
        completed_at: rec.completed_at,
        wait_reason: rec.wait_reason,
        start_now: rec.start_now,
        from_browser: rec.from_browser,
        category: rec.category(),
        mirrors: rec.mirror_statuses(),
    }
}

/// Loads the saved list, applies the schedule gate once (launch order: gate → queue), then
/// starts queued items as slots free up.
pub(crate) async fn run(engine: Arc<Engine>) {
    let records = engine.store.load_downloads().await;
    engine.queue.load(records, &engine.settings().categories);
    engine.schedule_evaluate(false).await;
    loop {
        let max = usize::from(engine.settings().max_active_downloads);
        let busy = engine.torrents_downloading().await;
        let open = engine.schedule_open();
        for id in engine.queue.take_startable(max, busy, open) {
            http::start_job(&engine, id);
        }
        tokio::select! {
            () = engine.queue.kick.notified() => {}
            () = tokio::time::sleep(SCHEDULE_POLL) => {}
        }
    }
}

impl Engine {
    /// Saves the item's current record (no event: progress is not a state change).
    pub(crate) async fn save_item(&self, id: &str) {
        let _guard = self.queue.commit.lock().await;
        if let Some(rec) = self.queue.get(id)
            && let Err(e) = self.store.save_download(&rec).await
        {
            tracing::warn!(download_id = %id, error = %e, "saving download failed");
        }
    }

    /// Saves the item and emits `download:changed`; returns the summary sent. "Start now" ends
    /// with completion (FR-045).
    pub(crate) async fn commit_item(&self, id: &str) -> Option<DownloadSummary> {
        let _guard = self.queue.commit.lock().await;
        self.queue.update(id, |r| {
            if r.state == DownloadState::Completed {
                r.start_now = false;
            }
        });
        let rec = self.queue.get(id)?;
        if let Err(e) = self.store.save_download(&rec).await {
            tracing::warn!(download_id = %id, error = %e, "saving download failed");
        }
        let summary = summary(&rec);
        self.emit(EngineEvent::DownloadChanged(summary.clone()));
        Some(summary)
    }
}
