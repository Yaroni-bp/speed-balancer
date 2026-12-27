//! State one download run shares between its supervisor, channel lanes and streams.
//! Locks are short and never held across an await.

use std::collections::BTreeMap;
use std::fs::File;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_core::adaptive::slow::SlowRule;
use sb_core::adaptive::speed::{ConnId, ConnSample, LaneSpeed};
use sb_core::api::{ActivePart, ChannelId};
use sb_core::ranges::RangeSet;
use sb_core::resume::save_done;
use sb_core::segment::{Planner, Step, Work, WorkId};
use tokio::sync::Notify;

use super::endpoints::Endpoints;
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

fn as_ms(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Default)]
struct GateWait {
    total: Duration,
    since: Option<Instant>,
}

/// Counters of one connection, and the lane's request to replace it.
#[derive(Default)]
pub(crate) struct ConnMeter {
    rx: AtomicU64,
    wait: Mutex<GateWait>,
    pub replace: Notify,
}

impl ConnMeter {
    fn wait_started(&self) {
        lock(&self.wait).since = Some(Instant::now());
    }

    fn wait_ended(&self) {
        let mut wait = lock(&self.wait);
        if let Some(since) = wait.since.take() {
            wait.total += since.elapsed();
        }
    }

    pub(crate) fn sample(&self, id: ConnId) -> ConnSample {
        let wait = lock(&self.wait);
        let running = wait.since.map_or(Duration::ZERO, |t| t.elapsed());
        ConnSample {
            id,
            rx: self.rx.load(Ordering::Relaxed),
            gated_ms: as_ms(wait.total + running),
        }
    }
}

/// Planner state of a ranged run for the details drawer (read-only copy, ARCHITECTURE §15.2).
pub(crate) struct SegmentSnapshot {
    pub size: u64,
    pub block: u64,
    pub done: RangeSet,
    /// Live attempts, older first.
    pub live: Vec<ActivePart>,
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

/// The speed switches (FR-074) as they were when the run started.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SpeedOpts {
    pub spread: bool,
    pub auto_tune: bool,
    pub mirrors: bool,
}

pub(crate) struct JobShared {
    /// For log lines; set from the engine when the run starts.
    pub download_id: String,
    pub file: Arc<File>,
    /// Where the connections go: the link, its server addresses and its mirrors.
    pub endpoints: Arc<Endpoints>,
    /// L11/L03 gates; set from the engine when the run starts.
    pub gates: RateGates,
    /// L04 byte ledger; set from the engine when the run starts.
    pub ledger: Ledger,
    /// Set from the settings when the run starts.
    pub opts: SpeedOpts,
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
    started: Instant,
    /// Outlives a lane: cooldown and cap hold for the whole run.
    slow: Mutex<BTreeMap<ChannelId, SlowRule>>,
}

impl JobShared {
    pub(crate) fn new(
        file: File,
        endpoints: Endpoints,
        size: Option<u64>,
        planner: Option<Planner>,
    ) -> Self {
        let progress = match planner {
            Some(p) => Progress::Ranged(Mutex::new(p)),
            None => Progress::Sequential {
                written: AtomicU64::new(0),
                done: AtomicBool::new(false),
            },
        };
        Self {
            download_id: String::new(),
            file: Arc::new(file),
            endpoints: Arc::new(endpoints),
            gates: RateGates::default(),
            ledger: Ledger::default(),
            opts: SpeedOpts::default(),
            size,
            progress,
            rx: Mutex::default(),
            targets: Mutex::default(),
            works: Mutex::default(),
            finished: Mutex::default(),
            revalidate: Mutex::default(),
            queue_empty_since: Mutex::default(),
            started: Instant::now(),
            slow: Mutex::default(),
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
            let live = works.keys().filter_map(|id| p.part(*id)).collect();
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
    /// `meter`: the connection they came over (a sequential run has none).
    pub(crate) async fn receive_rx(
        &self,
        channel: &ChannelId,
        bytes: u64,
        meter: Option<&ConnMeter>,
    ) {
        *lock(&self.rx).entry(channel.clone()).or_default() += bytes;
        if let Some(meter) = meter {
            meter.rx.fetch_add(bytes, Ordering::Relaxed);
            meter.wait_started();
        }
        self.gates
            .acquire(channel, bytes, AppTraffic::Download)
            .await;
        if let Some(meter) = meter {
            meter.wait_ended();
        }
    }

    pub(crate) fn rx_of(&self, channel: &ChannelId) -> u64 {
        lock(&self.rx).get(channel).copied().unwrap_or_default()
    }

    /// Time of this run, the clock of the speed samples and of `SlowRule`.
    pub(crate) fn run_ms(&self) -> u64 {
        as_ms(self.started.elapsed())
    }

    /// The channel's server answered 429/503.
    pub(crate) fn note_throttled(&self, channel: &ChannelId) {
        let now_ms = self.run_ms();
        let mut rules = lock(&self.slow);
        rules
            .entry(channel.clone())
            .or_default()
            .on_throttled(now_ms);
    }

    /// Work is queued. Without it idle streams split and race the tail, so connections stay as they are.
    pub(crate) fn has_queued(&self) -> bool {
        self.with_planner(|p| p.has_queued()).unwrap_or(false)
    }

    /// The slow connection to replace now; asked only while work is queued.
    pub(crate) fn pick_slow(
        &self,
        channel: &ChannelId,
        now_ms: u64,
        speed: &LaneSpeed,
    ) -> Option<ConnId> {
        let mut rules = lock(&self.slow);
        rules
            .entry(channel.clone())
            .or_default()
            .pick(now_ms, speed)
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
