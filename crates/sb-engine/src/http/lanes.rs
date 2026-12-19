//! One lane per channel: keeps `StreamCtl::target()` range streams running, grows after sustained
//! success, halves on 429/503 and gives the channel up after repeated failures. A draining lane
//! (channel no longer eligible, FR-056) starts nothing new and ends once its running ranges finish.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_core::adaptive::{MIN_STREAMS, StreamCtl};
use sb_core::api::ChannelId;
use tokio::task::JoinSet;

use super::shared::JobShared;
use super::worker::{StreamEnd, run_ranges};
use crate::error::EngineError;
use crate::net::ChannelClient;
use crate::net::lock;

/// Consecutive failed ranges on one channel before the job stops using it (avoid-channel rule).
const MAX_FAILS: u32 = 3;
const FAIL_BACKOFF: Duration = Duration::from_millis(500);
/// One halving per window, however many streams were refused at once.
const THROTTLE_WINDOW: Duration = Duration::from_secs(1);
/// Throttle windows at one stream before the channel is given up with `http_status`.
const MAX_THROTTLE_STRIKES: u32 = 5;

/// Lane state the streams report into.
#[derive(Default)]
pub(crate) struct LaneShared {
    ctl: Mutex<StreamCtl>,
    fails: AtomicU32,
    draining: AtomicBool,
}

impl LaneShared {
    /// Set by the supervisor; streams read it before taking their next range.
    pub(crate) fn set_draining(&self, on: bool) {
        self.draining.store(on, Ordering::Relaxed);
    }

    pub(crate) fn draining(&self) -> bool {
        self.draining.load(Ordering::Relaxed)
    }

    /// A range finished on this channel: the failure streak ends and the stream target may grow.
    pub(crate) fn range_ok(&self, job: &JobShared, channel: &ChannelId) {
        self.fails.store(0, Ordering::Relaxed);
        let target = {
            let mut ctl = lock(&self.ctl);
            ctl.on_ok();
            ctl.target()
        };
        job.set_target(channel, target);
    }
}

struct Lane {
    job: Arc<JobShared>,
    client: ChannelClient,
    shared: Arc<LaneShared>,
    streams: JoinSet<StreamEnd>,
    hold_until: Option<Instant>,
    last_halve: Option<Instant>,
    strikes: u32,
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
        strikes: 0,
    };
    lane.publish_target();
    loop {
        lane.fill();
        if lane.streams.is_empty() {
            if lane.stopping() {
                return Ok(());
            }
            tokio::time::sleep(FAIL_BACKOFF).await;
            continue;
        }
        let Some(joined) = lane.streams.join_next().await else {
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
        lock(&self.shared.ctl).target()
    }

    fn publish_target(&self) {
        self.job.set_target(self.client.channel(), self.target());
    }

    fn hold(&mut self, wait: Duration) {
        self.hold_until = Some(Instant::now() + wait);
    }

    /// Starts streams up to the target unless backing off or done.
    fn fill(&mut self) {
        let holding = self.hold_until.is_some_and(|t| Instant::now() < t);
        if holding || self.stopping() {
            return;
        }
        while self.streams.len() < usize::from(self.target()) {
            let stream = run_ranges(self.job.clone(), self.client.clone(), self.shared.clone());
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
        let fails = self.shared.fails.fetch_add(1, Ordering::Relaxed) + 1;
        if fails >= MAX_FAILS {
            return Err(err);
        }
        self.hold(FAIL_BACKOFF);
        Ok(())
    }

    fn throttled(&mut self, status: u16) -> Result<(), EngineError> {
        self.hold(THROTTLE_WINDOW);
        if self
            .last_halve
            .is_some_and(|t| t.elapsed() < THROTTLE_WINDOW)
        {
            return Ok(());
        }
        self.last_halve = Some(Instant::now());
        lock(&self.shared.ctl).on_throttled(status);
        self.publish_target();
        if self.target() == MIN_STREAMS {
            self.strikes += 1;
            if self.strikes > MAX_THROTTLE_STRIKES {
                return Err(EngineError::HttpStatus(status));
            }
        }
        Ok(())
    }
}
