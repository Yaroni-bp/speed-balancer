//! HTTP segmented downloader: link probe, per-download job, range streams per channel, part-file writer.

mod addrs;
mod ctx;
mod endpoints;
mod file;
mod job;
mod lanes;
mod mirrors;
mod probe;
mod shared;
mod supervise;
mod worker;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(any(test, feature = "testkit"))]
use sb_core::api::ChannelSegments;
use sb_core::api::{ChannelHealth, ChannelId, ChannelRole, DownloadId};
use tokio::task::JoinHandle;

pub(crate) use file::{PART_EXT, delete_inside, final_path, is_own_file, reserve_part};
pub(crate) use probe::Probed;
pub(crate) use shared::SegmentSnapshot;

use crate::channels::Registry;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::handoff::HandoffCtx;
use crate::net::lock;
use shared::JobShared;

/// A probed link stays usable for `download_add` this long (contract: SourceToken).
const TOKEN_TTL: Duration = Duration::from_secs(10 * 60);

/// The current run's shared state; replaced when a job re-validates and starts over.
type Slot = Arc<Mutex<Option<Arc<JobShared>>>>;

struct JobEntry {
    generation: u64,
    task: JoinHandle<()>,
    slot: Slot,
    /// Set once the data is complete: a pause then waits for the rename instead of aborting it.
    finishing: Arc<AtomicBool>,
}

/// Downloader state held by `Engine`.
#[derive(Default)]
pub(crate) struct HttpState {
    probes: Mutex<HashMap<String, (Instant, Probed)>>,
    jobs: Mutex<HashMap<DownloadId, JobEntry>>,
    generation: AtomicU64,
    /// Browser context of handed items, memory only: kept across pause/resume and errors, dropped on
    /// completion, removal and quit (FR-051).
    ctxs: Mutex<HashMap<DownloadId, Arc<HandoffCtx>>>,
}

impl HttpState {
    fn remember(&self, token: String, probed: Probed) {
        let mut probes = lock(&self.probes);
        probes.retain(|_, (at, _)| at.elapsed() < TOKEN_TTL);
        probes.insert(token, (Instant::now(), probed));
    }

    /// A live probe result; tokens are reusable until they expire, so a failed add can be retried.
    pub(crate) fn probe(&self, token: &str) -> Option<Probed> {
        lock(&self.probes)
            .get(token)
            .filter(|(at, _)| at.elapsed() < TOKEN_TTL)
            .map(|(_, p)| p.clone())
    }

    /// Every token probed with that handoff (its offer ended): a later `download_add` → `not_found`.
    pub(crate) fn forget_handoff(&self, handoff: &str) {
        lock(&self.probes).retain(|_, (_, p)| p.handoff.as_deref() != Some(handoff));
    }

    pub(crate) fn set_ctx(&self, id: &str, ctx: Arc<HandoffCtx>) {
        lock(&self.ctxs).insert(id.to_owned(), ctx);
    }

    pub(crate) fn ctx(&self, id: &str) -> Option<Arc<HandoffCtx>> {
        lock(&self.ctxs).get(id).cloned()
    }

    pub(crate) fn drop_ctx(&self, id: &str) {
        lock(&self.ctxs).remove(id);
    }

    /// Aborts every job (quit or a test restart) and drops every browser context; progress was
    /// saved by the last 2 s flush.
    pub(crate) fn abort_all(&self) {
        for (_, entry) in lock(&self.jobs).drain() {
            entry.task.abort();
        }
        lock(&self.ctxs).clear();
        lock(&self.probes).clear();
    }

    /// Planner snapshot of a running ranged job; `None` when nothing runs or the run is sequential.
    pub(crate) fn segment_snapshot(&self, id: &str) -> Option<SegmentSnapshot> {
        let slot = lock(&self.jobs).get(id).map(|e| e.slot.clone())?;
        let shared = lock(&slot).clone()?;
        shared.segment_snapshot()
    }

    /// Drops the job's entry unless a newer run of the same item replaced it.
    fn forget(&self, id: &str, generation: u64) {
        let mut jobs = lock(&self.jobs);
        if jobs.get(id).is_some_and(|e| e.generation == generation) {
            jobs.remove(id);
        }
    }
}

/// Runs blocking file work off the runtime threads.
pub(crate) async fn run_blocking<R: Send + 'static>(
    f: impl FnOnce() -> std::io::Result<R> + Send + 'static,
) -> Result<R, EngineError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| EngineError::Internal("file task failed"))?
        .map_err(EngineError::from)
}

/// Starts the download task of a queued HTTP item (the queue already marked it `probing`).
pub(crate) fn start_job(engine: &Arc<Engine>, id: DownloadId) {
    let generation = engine.http.generation.fetch_add(1, Ordering::Relaxed);
    let slot: Slot = Arc::default();
    let finishing = Arc::new(AtomicBool::new(false));
    let run = job::Run {
        engine: engine.clone(),
        id: id.clone(),
        slot: slot.clone(),
        finishing: finishing.clone(),
    };
    let task = tokio::spawn(job::run(run, generation));
    let entry = JobEntry {
        generation,
        task,
        slot,
        finishing,
    };
    if let Some(old) = lock(&engine.http.jobs).insert(id, entry) {
        old.task.abort();
    }
}

/// Stops a running job and returns its flushed done ranges (`None` when nothing was running or
/// the run had not opened its file yet). A job that is already renaming its file is awaited.
pub(crate) async fn stop_job(engine: &Engine, id: &str) -> Option<Vec<[u64; 2]>> {
    let entry = lock(&engine.http.jobs).remove(id)?;
    if !entry.finishing.load(Ordering::Acquire) {
        entry.task.abort();
    }
    let _ = entry.task.await;
    let shared = lock(&entry.slot).clone()?;
    shared.flush().await.ok()
}

/// A channel that can carry a download: present, not failing its health check, socket binding works.
fn is_usable(reg: &Registry, id: &str) -> bool {
    reg.entries().any(|e| {
        e.channel.id == id
            && !e.channel.bind_failed
            && matches!(
                e.channel.health,
                ChannelHealth::Ok | ChannelHealth::Checking
            )
    })
}

/// Whether a lane on `id` that is no longer wanted may finish its running ranges (FR-056): only
/// when it left by role. Deselected, combining off, down, gone or capped (L04) → stop at once.
pub(crate) fn can_finish(engine: &Engine, id: &str) -> bool {
    if !engine.combining() {
        return false;
    }
    let reg = engine.channels.registry();
    let selected = reg
        .entries()
        .any(|e| e.channel.id == id && e.channel.selected);
    selected && is_usable(&reg, id) && !reg.is_capped(id)
}

/// Channels new work of an item goes to: its own that are eligible (FR-055) when combining is on;
/// an item that names none gets the default-route channel if eligible, else every eligible one.
/// Combining off: only the default-route channel (D14), unless it is capped.
pub(crate) fn desired_channels(engine: &Engine, item: &[ChannelId]) -> Vec<ChannelId> {
    let default = engine.platform.net.default_channel();
    if !engine.combining() {
        let reg = engine.channels.registry();
        let usable = |d: &ChannelId| is_usable(&reg, d) && !reg.is_capped(d);
        return default.filter(usable).into_iter().collect();
    }
    let eligible = engine.eligibility();
    if item.is_empty() {
        return match default.filter(|d| eligible.contains(d)) {
            Some(d) => vec![d],
            None => eligible.ids,
        };
    }
    item.iter()
        .filter(|id| eligible.contains(id))
        .cloned()
        .collect()
}

/// FR-059: every channel the item may use (its selected ones, all selected when it names none;
/// the default-route channel when combining is off) is at its data cap → it waits with `dataCap`.
pub(crate) fn all_capped(engine: &Engine, item: &[ChannelId]) -> bool {
    let default = engine.platform.net.default_channel();
    let combining = engine.combining();
    let reg = engine.channels.registry();
    let usable: Vec<ChannelId> = if combining {
        reg.entries()
            .map(|e| &e.channel)
            .filter(|c| c.selected && (item.is_empty() || item.contains(&c.id)))
            .map(|c| c.id.clone())
            .collect()
    } else {
        default.into_iter().collect()
    };
    !usable.is_empty() && usable.iter().all(|id| reg.is_capped(id))
}

/// A usable backup of the item is held back only by an eligible main (FR-055): when that main fails
/// before its health check notices, the backup takes over once it does.
pub(crate) fn backup_held(engine: &Engine, item: &[ChannelId]) -> bool {
    if !engine.combining() {
        return false;
    }
    let reg = engine.channels.registry();
    let eligible = reg.eligibility();
    reg.entries().any(|e| {
        let c = &e.channel;
        c.role == ChannelRole::Backup
            && c.selected
            && c.health == ChannelHealth::Ok
            && !c.bind_failed
            && !eligible.contains(&c.id)
            && item.contains(&c.id)
    })
}

/// Channel for a link probe: the default-route channel when eligible, else the first eligible one.
fn probe_channel(engine: &Engine) -> Option<ChannelId> {
    if !engine.combining() {
        return desired_channels(engine, &[]).into_iter().next();
    }
    let eligible = engine.eligibility();
    let default = engine.platform.net.default_channel();
    default
        .filter(|d| eligible.contains(d))
        .or_else(|| eligible.ids.first().cloned())
}

impl Engine {
    /// Stream target per channel of a running item (testkit only: proves 429 back-off).
    #[cfg(any(test, feature = "testkit"))]
    pub fn http_stream_targets(&self, id: &str) -> Vec<(ChannelId, u8)> {
        let slot = lock(&self.http.jobs).get(id).map(|e| e.slot.clone());
        let shared = slot.and_then(|s| lock(&s).clone());
        shared.map(|s| s.targets()).unwrap_or_default()
    }

    /// Finished and live attempts of `channel` in the item's running ranged run (testkit only:
    /// proves FR-056 draining).
    #[cfg(any(test, feature = "testkit"))]
    pub fn http_channel_segments(&self, id: &str, channel: &str) -> Option<ChannelSegments> {
        let snapshot = self.http.segment_snapshot(id)?;
        let live = snapshot.live.iter();
        let active = live.filter(|part| part.channel_id == channel).count();
        Some(ChannelSegments {
            id: channel.to_owned(),
            done: snapshot.finished.get(channel).copied().unwrap_or(0),
            active: active as u64,
        })
    }

    /// Whether the item still holds its browser context (testkit only: proves when it is dropped).
    #[cfg(any(test, feature = "testkit"))]
    pub fn has_handoff_ctx(&self, id: &str) -> bool {
        self.http.ctx(id).is_some()
    }
}
