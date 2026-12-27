//! One lane per channel: keeps `StreamCtl::target()` range streams running, grows after sustained
//! success, halves on 429/503 and gives the channel up after failures without progress. A draining lane
//! (channel no longer eligible, FR-056) starts nothing new and ends once its running ranges finish.
//! Once per second it measures its connections and has a much slower one replaced (FR-079);
//! with auto-tune on it also looks for the connection count that is still worth it (FR-076).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_core::adaptive::speed::{ConnId, ConnSample, LaneSpeed, SAMPLE_EVERY_MS};
use sb_core::adaptive::tune::{LaneState, Tuner};
use sb_core::adaptive::{MIN_STREAMS, StreamCtl};
use sb_core::api::ChannelId;
use tokio::task::JoinSet;

use super::shared::{ConnMeter, JobShared};
use super::worker::{StreamEnd, run_ranges};
use crate::error::EngineError;
use crate::net::ChannelClient;
use crate::net::lock;

/// Consecutive failure windows without progress on one channel before the job stops using it (avoid-channel rule).
const MAX_FAILS: u32 = 3;
/// Also the failure window: streams dropped together count as one failure.
const FAIL_BACKOFF: Duration = Duration::from_millis(500);
/// How often a lane with running streams checks for a grown target or an ended backoff.
const LANE_POLL: Duration = Duration::from_millis(250);
/// One halving per window, however many streams were refused at once.
const THROTTLE_WINDOW: Duration = Duration::from_secs(1);
/// Throttle windows at one stream before the channel is given up with `http_status`.
const MAX_THROTTLE_STRIKES: u32 = 5;

struct LaneStreams {
    ctl: StreamCtl,
    /// Streams that did not end yet, whether or not the lane has joined them.
    running: usize,
}

#[derive(Default)]
struct Conns {
    next_id: ConnId,
    open: BTreeMap<ConnId, Arc<ConnMeter>>,
}

/// Lane state the streams report into.
pub(crate) struct LaneShared {
    streams: Mutex<LaneStreams>,
    /// Bytes were written since the lane last looked.
    progressed: AtomicBool,
    draining: AtomicBool,
    conns: Mutex<Conns>,
}

impl LaneShared {
    /// `limit`: the user's connections per channel.
    pub(crate) fn new(limit: u8, auto_tune: bool) -> Self {
        let ctl = if auto_tune {
            StreamCtl::auto_tuned(limit)
        } else {
            StreamCtl::new(limit)
        };
        let streams = LaneStreams { ctl, running: 0 };
        Self {
            streams: Mutex::new(streams),
            progressed: AtomicBool::new(false),
            draining: AtomicBool::new(false),
            conns: Mutex::default(),
        }
    }

    fn target(&self) -> u8 {
        lock(&self.streams).ctl.target()
    }

    fn running(&self) -> usize {
        lock(&self.streams).running
    }

    fn update_ctl(
        &self,
        job: &JobShared,
        channel: &ChannelId,
        change: impl FnOnce(&mut StreamCtl),
    ) {
        let mut streams = lock(&self.streams);
        change(&mut streams.ctl);
        job.set_target(channel, streams.ctl.target());
    }

    /// The user's limit, repeated on every supervisor tick; running streams follow it.
    pub(crate) fn set_limit(&self, job: &JobShared, channel: &ChannelId, limit: u8) {
        self.update_ctl(job, channel, |ctl| ctl.set_limit(limit));
    }

    /// Set by the supervisor; streams read it before taking their next range.
    pub(crate) fn set_draining(&self, on: bool) {
        self.draining.store(on, Ordering::Relaxed);
    }

    pub(crate) fn draining(&self) -> bool {
        self.draining.load(Ordering::Relaxed)
    }

    /// Written bytes prove the channel works, so its failure streaks end.
    pub(crate) fn mark_progress(&self) {
        self.progressed.store(true, Ordering::Relaxed);
    }

    /// A range finished on this channel: the stream target may grow.
    pub(crate) fn range_ok(&self, job: &JobShared, channel: &ChannelId) {
        self.update_ctl(job, channel, StreamCtl::on_ok);
    }

    fn conn_samples(&self) -> Vec<ConnSample> {
        let conns = lock(&self.conns);
        conns.open.iter().map(|(id, m)| m.sample(*id)).collect()
    }

    /// Asks the connection's stream to go on with a new one.
    fn replace_conn(&self, id: ConnId) {
        if let Some(meter) = lock(&self.conns).open.get(&id) {
            meter.replace.notify_one();
        }
    }
}

/// A connection as the lane measures it; forgotten on drop.
pub(crate) struct LaneConn {
    lane: Arc<LaneShared>,
    id: ConnId,
    pub(crate) meter: Arc<ConnMeter>,
}

impl LaneConn {
    /// A new id with zero counters: age and window start now.
    pub(crate) fn open(lane: Arc<LaneShared>) -> Self {
        let meter = Arc::new(ConnMeter::default());
        let mut conns = lock(&lane.conns);
        let id = conns.next_id;
        conns.next_id += 1;
        conns.open.insert(id, meter.clone());
        drop(conns);
        Self { lane, id, meter }
    }
}

impl Drop for LaneConn {
    fn drop(&mut self) {
        lock(&self.lane.conns).open.remove(&self.id);
    }
}

/// A stream's place among the lane's running ones; freed however the stream ends (abort included).
pub(crate) struct StreamSlot {
    pub(crate) lane: Arc<LaneShared>,
    held: bool,
}

impl StreamSlot {
    fn take(lane: Arc<LaneShared>) -> Self {
        lock(&lane.streams).running += 1;
        Self { lane, held: true }
    }

    /// True when more streams run than the target allows: this one must end. Check and release are
    /// one step, so only the surplus ends.
    pub(crate) fn leave_if_surplus(&mut self) -> bool {
        let mut streams = lock(&self.lane.streams);
        let surplus = self.held && streams.running > usize::from(streams.ctl.target());
        if surplus {
            streams.running -= 1;
            self.held = false;
        }
        surplus
    }
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        if self.held {
            lock(&self.lane.streams).running -= 1;
        }
    }
}

struct Lane {
    job: Arc<JobShared>,
    client: ChannelClient,
    shared: Arc<LaneShared>,
    streams: JoinSet<StreamEnd>,
    hold_until: Option<Instant>,
    last_halve: Option<Instant>,
    last_fail: Option<Instant>,
    fails: u32,
    strikes: u32,
    speed: LaneSpeed,
    next_sample_ms: u64,
    tuner: Tuner,
    /// A hold began since the last sample; it may be over by the next one.
    was_held: bool,
}

/// Runs the channel's streams until the file is complete (`Ok`) or the channel is given up (`Err`).
/// Dropping the future aborts its streams; the caller then returns their ranges to the queue.
pub(crate) async fn run_lane(
    job: Arc<JobShared>,
    client: ChannelClient,
    shared: Arc<LaneShared>,
) -> Result<(), EngineError> {
    let mut lane = Lane {
        job,
        client,
        shared,
        streams: JoinSet::new(),
        hold_until: None,
        last_halve: None,
        last_fail: None,
        fails: 0,
        strikes: 0,
        speed: LaneSpeed::new(),
        next_sample_ms: 0,
        tuner: Tuner::default(),
        was_held: false,
    };
    lane.publish_target();
    loop {
        lane.fill();
        lane.watch_speed();
        if lane.streams.is_empty() {
            if lane.stopping() {
                return Ok(());
            }
            tokio::time::sleep(LANE_POLL).await;
            continue;
        }
        let ended = tokio::time::timeout(LANE_POLL, lane.streams.join_next()).await;
        let Ok(Some(joined)) = ended else {
            continue;
        };
        let end = joined.unwrap_or(StreamEnd::Failed(EngineError::Internal(
            "stream task failed",
        )));
        lane.on_end(end)?;
    }
}

impl Lane {
    fn stopping(&self) -> bool {
        self.shared.draining() || self.job.is_finished() || self.job.revalidate_status().is_some()
    }

    fn target(&self) -> u8 {
        self.shared.target()
    }

    fn publish_target(&self) {
        self.job.set_target(self.client.channel(), self.target());
    }

    /// Never shortens a longer hold that is already running.
    fn hold(&mut self, wait: Duration) {
        self.hold_until = self.hold_until.max(Some(Instant::now() + wait));
        self.was_held = true;
    }

    fn holding(&self) -> bool {
        self.hold_until.is_some_and(|t| Instant::now() < t)
    }

    /// Samples the connections once per second and has one replaced when it is much slower than the
    /// others; not a failure, so hold, fails and target stay as they are.
    fn watch_speed(&mut self) {
        let now_ms = self.job.run_ms();
        if now_ms < self.next_sample_ms {
            return;
        }
        self.next_sample_ms = now_ms + SAMPLE_EVERY_MS;
        let channel = self.client.channel();
        self.speed
            .sample(now_ms, self.job.rx_of(channel), &self.shared.conn_samples());
        let blocked = self.holding()
            || self.stopping()
            || self.job.ledger.is_stopped(channel)
            || !self.job.has_queued();
        if !blocked && !self.tuner.probing() {
            self.replace_slow(now_ms);
        }
        self.tune(now_ms, blocked);
    }

    fn replace_slow(&mut self, now_ms: u64) {
        let channel = self.client.channel();
        if let Some(id) = self.job.pick_slow(channel, now_ms, &self.speed) {
            self.shared.replace_conn(id);
            self.tuner.restart_baseline();
        }
    }

    fn tune(&mut self, now_ms: u64, blocked: bool) {
        let lane = LaneState {
            now_ms,
            running: self.shared.running(),
            blocked: std::mem::take(&mut self.was_held) || blocked,
        };
        let (tuner, speed) = (&mut self.tuner, &self.speed);
        self.shared
            .update_ctl(&self.job, self.client.channel(), |ctl| {
                tuner.tick(ctl, lane, speed);
            });
    }

    fn reset_streaks_on_progress(&mut self) {
        if self.shared.progressed.swap(false, Ordering::Relaxed) {
            self.fails = 0;
            self.strikes = 0;
        }
    }

    /// Starts streams up to the target unless backing off or done.
    fn fill(&mut self) {
        if self.holding() || self.stopping() {
            return;
        }
        while self.streams.len() < usize::from(self.target()) {
            let stream = run_ranges(
                self.job.clone(),
                self.client.clone(),
                StreamSlot::take(self.shared.clone()),
            );
            self.streams.spawn(stream);
        }
    }

    fn on_end(&mut self, end: StreamEnd) -> Result<(), EngineError> {
        match end {
            StreamEnd::Finished => Ok(()),
            StreamEnd::Throttled(status) => self.throttled(status),
            // The adapter is gone: no point in retrying on it.
            StreamEnd::Failed(EngineError::BindFailed) => Err(EngineError::BindFailed),
            StreamEnd::Failed(err) => self.failed(err),
        }
    }

    fn failed(&mut self, err: EngineError) -> Result<(), EngineError> {
        self.reset_streaks_on_progress();
        if self.last_fail.is_some_and(|t| t.elapsed() < FAIL_BACKOFF) {
            self.fails = self.fails.max(1);
            return Ok(());
        }
        self.last_fail = Some(Instant::now());
        self.fails += 1;
        if self.fails >= MAX_FAILS {
            return Err(err);
        }
        self.hold(FAIL_BACKOFF);
        Ok(())
    }

    fn throttled(&mut self, status: u16) -> Result<(), EngineError> {
        self.job.note_throttled(self.client.channel());
        self.tuner.on_throttled(self.job.run_ms());
        self.reset_streaks_on_progress();
        self.hold(THROTTLE_WINDOW);
        if self
            .last_halve
            .is_some_and(|t| t.elapsed() < THROTTLE_WINDOW)
        {
            return Ok(());
        }
        self.last_halve = Some(Instant::now());
        self.shared
            .update_ctl(&self.job, self.client.channel(), |ctl| {
                ctl.on_throttled(status)
            });
        if self.target() == MIN_STREAMS {
            self.strikes += 1;
            if self.strikes > MAX_THROTTLE_STRIKES {
                return Err(EngineError::HttpStatus(status));
            }
        }
        Ok(())
    }
}
