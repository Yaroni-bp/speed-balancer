//! State one download run shares between its supervisor, channel lanes and streams.
//! Locks are short and never held across an await.

use std::collections::BTreeMap;
use std::fs::File;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hyper::header::HeaderValue;
use sb_core::api::ChannelId;
use sb_core::ranges::RangeSet;
use sb_core::resume::save_done;
use sb_core::segment::{Planner, Step, Work, WorkId};
use url::Url;

use super::ctx::RequestCtx;
use crate::error::EngineError;
use crate::ledger::Ledger;
use crate::net::lock;
use crate::ratelimit::{AppTraffic, RateGates};

/// An idle stream waits this long after the queue ran dry before it splits or hedges, so a tail
/// that is about to finish is not raced at once.
const HEDGE_DELAY: Duration = Duration::from_secs(1);

/// What an idle stream should do next.
pub(crate) enum Pull {
    Work(Work),
    /// Nothing to take yet (queue empty, hedge delay running); ask again shortly.
    Wait,
    /// The file is complete or the run is being re-validated.
    Finished,
}

/// Planner state of a ranged run for the details drawer (read-only copy, ARCHITECTURE §15.2).
pub(crate) struct SegmentSnapshot {
    pub size: u64,
    pub block: u64,
    pub done: RangeSet,
    /// Live attempts: channel and what each still has to fetch.
    pub live: Vec<(ChannelId, Range<u64>)>,
    /// Attempts each channel finished in this run.
    pub finished: BTreeMap<ChannelId, u64>,
}

/// Ranged runs track bytes in the planner; a sequential run (no ranges) only counts them.
enum Progress {
    Ranged(Mutex<Planner>),
    Sequential {
        written: AtomicU64,
        done: AtomicBool,
    },
}

pub(crate) struct JobShared {
    pub file: Arc<File>,
    pub url: Url,
    /// `If-Range` value (ETag, else Last-Modified), so a changed file never yields a 206.
    pub if_range: Option<HeaderValue>,
    /// Browser headers for this run's requests; set from the run's probe chain.
    pub ctx: RequestCtx,
    /// L11/L03 gates; set from the engine when the run starts.
    pub gates: RateGates,
    /// L04 byte ledger; set from the engine when the run starts.
    pub ledger: Ledger,
    pub size: Option<u64>,
    progress: Progress,
    rx: Mutex<BTreeMap<ChannelId, u64>>,
    targets: Mutex<BTreeMap<ChannelId, u8>>,
    /// Handed-out attempts by channel; ids the planner dropped are pruned on read.
    works: Mutex<BTreeMap<WorkId, ChannelId>>,
    finished: Mutex<BTreeMap<ChannelId, u64>>,
    /// Status of the answer that made the run re-validate (200, 3xx or a wrong 206).
    revalidate: Mutex<Option<u16>>,
    queue_empty_since: Mutex<Option<Instant>>,
}

impl JobShared {
    pub(crate) fn new(file: File, url: Url, size: Option<u64>, planner: Option<Planner>) -> Self {
        let progress = match planner {
            Some(p) => Progress::Ranged(Mutex::new(p)),
            None => Progress::Sequential {
                written: AtomicU64::new(0),
                done: AtomicBool::new(false),
            },
        };
        Self {
            file: Arc::new(file),
            url,
            if_range: None,
            ctx: RequestCtx::default(),
            gates: RateGates::default(),
            ledger: Ledger::default(),
            size,
            progress,
            rx: Mutex::default(),
            targets: Mutex::default(),
            works: Mutex::default(),
            finished: Mutex::default(),
            revalidate: Mutex::default(),
            queue_empty_since: Mutex::default(),
        }
    }

    pub(crate) fn is_ranged(&self) -> bool {
        matches!(self.progress, Progress::Ranged(_))
    }

    fn with_planner<R>(&self, f: impl FnOnce(&mut Planner) -> R) -> Option<R> {
        match &self.progress {
            Progress::Ranged(p) => Some(f(&mut lock(p))),
            Progress::Sequential { .. } => None,
        }
    }

    /// Queued work first; once the queue has been empty for `HEDGE_DELAY`, a split or hedge.
    pub(crate) fn pull(&self, channel: &ChannelId) -> Pull {
        if self.revalidate_status().is_some() {
            return Pull::Finished;
        }
        let mut empty_since = lock(&self.queue_empty_since);
        let pulled = self.with_planner(|p| {
            if p.is_finished() {
                return Pull::Finished;
            }
            if let Some(work) = p.next(channel) {
                *empty_since = None;
                return Pull::Work(work);
            }
            // Checked before asking: split_or_hedge starts the attempt it returns.
            if empty_since.get_or_insert_with(Instant::now).elapsed() < HEDGE_DELAY {
                return Pull::Wait;
            }
            p.split_or_hedge(channel).map_or(Pull::Wait, Pull::Work)
        });
        if let Some(Pull::Work(work)) = &pulled {
            lock(&self.works).insert(work.id, work.channel.clone());
        }
        pulled.unwrap_or(Pull::Finished)
    }

    pub(crate) fn remaining(&self, id: WorkId) -> Option<Range<u64>> {
        self.with_planner(|p| p.remaining(id)).flatten()
    }

    /// Records bytes already written at the attempt's cursor.
    pub(crate) fn advance(&self, id: WorkId, bytes: u64) -> Step {
        self.with_planner(|p| p.advance(id, bytes))
            .unwrap_or(Step::Stop)
    }

    /// Counts the segment for its channel only if the attempt was still live (a hedge loser was
    /// already withdrawn by the winner and does not count).
    pub(crate) fn complete(&self, id: WorkId) {
        let live = self.with_planner(|p| {
            let live = p.remaining(id).is_some();
            p.complete(id);
            live
        });
        let channel = lock(&self.works).remove(&id);
        if let (Some(true), Some(channel)) = (live, channel) {
            *lock(&self.finished).entry(channel).or_default() += 1;
        }
    }

    pub(crate) fn fail(&self, id: WorkId) {
        self.with_planner(|p| p.fail(id));
        lock(&self.works).remove(&id);
    }

    /// Ranged run only; attempts the planner dropped (channel down, hedge losers) are pruned.
    pub(crate) fn segment_snapshot(&self) -> Option<SegmentSnapshot> {
        let size = self.size?;
        let finished = lock(&self.finished).clone();
        let mut works = lock(&self.works);
        self.with_planner(|p| {
            works.retain(|id, _| p.remaining(*id).is_some());
            let live = works
                .iter()
                .filter_map(|(id, ch)| Some((ch.clone(), p.remaining(*id)?)))
                .collect();
            SegmentSnapshot {
                size,
                block: p.block(),
                done: p.done().clone(),
                live,
                finished,
            }
        })
    }

    /// The channel's in-flight ranges return to the queue (FR-011).
    pub(crate) fn channel_down(&self, channel: &ChannelId) {
        self.with_planner(|p| p.channel_down(channel));
    }

    /// Sequential run: `bytes` more were written from offset 0 on.
    pub(crate) fn add_written(&self, bytes: u64) {
        if let Progress::Sequential { written, .. } = &self.progress {
            written.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// Sequential run: starts over from offset 0 (another channel took over).
    pub(crate) fn reset_written(&self) {
        if let Progress::Sequential { written, .. } = &self.progress {
            written.store(0, Ordering::Relaxed);
        }
    }

    pub(crate) fn mark_sequential_done(&self) {
        if let Progress::Sequential { done, .. } = &self.progress {
            done.store(true, Ordering::Release);
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        match &self.progress {
            Progress::Ranged(p) => lock(p).is_finished(),
            Progress::Sequential { done, .. } => done.load(Ordering::Acquire),
        }
    }

    pub(crate) fn done_bytes(&self) -> u64 {
        match &self.progress {
            Progress::Ranged(p) => lock(p).done().total(),
            Progress::Sequential { written, .. } => written.load(Ordering::Relaxed),
        }
    }

    /// `doneRanges` to persist; a sequential run can't be resumed, so it saves none.
    fn done_ranges(&self) -> Vec<[u64; 2]> {
        self.with_planner(|p| save_done(p.done()))
            .unwrap_or_default()
    }

    /// Snapshot of the written ranges, then fsync: the saved ranges are always on disk.
    pub(crate) async fn flush(&self) -> Result<Vec<[u64; 2]>, EngineError> {
        let done = self.done_ranges();
        self.sync().await?;
        Ok(done)
    }

    pub(crate) async fn sync(&self) -> Result<(), EngineError> {
        let file = self.file.clone();
        tokio::task::spawn_blocking(move || file.sync_data())
            .await
            .map_err(|_| EngineError::Internal("sync task failed"))??;
        Ok(())
    }

    /// Counts `bytes` received on `channel`, then waits on its speed limits before the next read.
    pub(crate) async fn receive_rx(&self, channel: &ChannelId, bytes: u64) {
        *lock(&self.rx).entry(channel.clone()).or_default() += bytes;
        self.gates
            .acquire(channel, bytes, AppTraffic::Download)
            .await;
    }

    /// Bytes received per channel in this run (engine counters for `DownloadLive.channels`).
    pub(crate) fn rx_totals(&self) -> BTreeMap<ChannelId, u64> {
        lock(&self.rx).clone()
    }

    pub(crate) fn set_target(&self, channel: &ChannelId, target: u8) {
        lock(&self.targets).insert(channel.clone(), target);
    }

    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn targets(&self) -> Vec<(ChannelId, u8)> {
        lock(&self.targets)
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    pub(crate) fn request_revalidate(&self, status: u16) {
        lock(&self.revalidate).get_or_insert(status);
    }

    pub(crate) fn revalidate_status(&self) -> Option<u16> {
        *lock(&self.revalidate)
    }
}
