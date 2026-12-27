//! The run supervisor: starts, drains and stops channel lanes as channels come and go, eligibility
//! moves (FR-055/056) or combining flips; reports live numbers every second and persists flushed
//! progress every 2 s.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sb_core::api::{ChannelId, ChannelShare, DownloadLive, ErrorCode};
use sb_core::stats::Meter;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use super::endpoints::Families;
use super::lanes::{LaneShared, run_lane};
use super::mirrors::Mirrors;
use super::shared::JobShared;
use super::worker::run_sequential;
use super::{all_capped, backup_held, can_finish, desired_channels};
use crate::engine::{Engine, now_ms};
use crate::error::EngineError;
use crate::net::client_for;

const TICK: Duration = Duration::from_millis(250);
const STATS_EVERY: Duration = Duration::from_secs(1);
/// ARCHITECTURE §6: progress saved every 2 s while active.
const PERSIST_EVERY: Duration = Duration::from_secs(2);

/// How a transfer ended without an error.
pub(crate) enum TransferEnd {
    Done,
    /// A response showed the remote file may have changed (its status); prepare again.
    Revalidate(u16),
}

/// A running lane and the state its streams read (the drain flag).
struct LaneTask {
    task: JoinHandle<Result<(), EngineError>>,
    shared: Arc<LaneShared>,
}

struct Supervisor<'a> {
    engine: &'a Arc<Engine>,
    id: &'a str,
    job: Arc<JobShared>,
    item_channels: Vec<ChannelId>,
    lanes: BTreeMap<ChannelId, LaneTask>,
    /// Channels that failed in this run; not used again while they stay eligible (avoid-channel rule).
    benched: BTreeSet<ChannelId>,
    /// Since when no lane runs (see `give_up`).
    idle_since: Option<Instant>,
    seen: BTreeSet<ChannelId>,
    last_err: Option<EngineError>,
    meter: Meter,
    last_rx: BTreeMap<ChannelId, u64>,
    mirrors: Mirrors,
}

/// Lane tasks are separate tokio tasks: aborting the job (pause, remove) must stop them too.
impl Drop for Supervisor<'_> {
    fn drop(&mut self) {
        for lane in self.lanes.values() {
            lane.task.abort();
        }
    }
}

/// Drives one transfer until the file is complete, a re-validation is needed or no channel is left.
pub(crate) async fn supervise(
    engine: &Arc<Engine>,
    id: &str,
    job: Arc<JobShared>,
    item_channels: Vec<ChannelId>,
) -> Result<TransferEnd, EngineError> {
    let mirrors = Mirrors::start(engine, id, &job);
    let mut sup = Supervisor {
        engine,
        id,
        job,
        item_channels,
        lanes: BTreeMap::new(),
        benched: BTreeSet::new(),
        idle_since: None,
        seen: BTreeSet::new(),
        last_err: None,
        meter: Meter::new(),
        last_rx: BTreeMap::new(),
        mirrors,
    };
    sup.drive().await
}

impl Supervisor<'_> {
    async fn drive(&mut self) -> Result<TransferEnd, EngineError> {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (mut last_stats, mut last_persist) = (Instant::now(), Instant::now());
        loop {
            tick.tick().await;
            // Asked before the notes are saved: a wrong file seen until then must reach the record.
            let revalidate = self.job.revalidate_status();
            self.mirrors.sync(self.engine, &self.job).await;
            if let Some(status) = revalidate {
                return Ok(TransferEnd::Revalidate(status));
            }
            self.reap().await;
            if self.job.is_finished() {
                return Ok(TransferEnd::Done);
            }
            self.apply_limit();
            self.balance();
            if self.give_up() {
                return Err(self.last_err.take().unwrap_or(ErrorCode::NoChannels.into()));
            }
            if last_stats.elapsed() >= STATS_EVERY {
                self.report();
                last_stats = Instant::now();
            }
            if last_persist.elapsed() >= PERSIST_EVERY {
                self.persist().await;
                last_persist = Instant::now();
            }
        }
    }

    /// A changed "connections per channel" reaches running lanes; a sequential run has one stream.
    fn apply_limit(&self) {
        if !self.job.is_ranged() {
            return;
        }
        let limit = self.engine.connections_per_channel();
        for (ch, lane) in &self.lanes {
            lane.shared.set_limit(&self.job, ch, limit);
        }
    }

    /// Collects ended lanes; a failed one is benched and its error kept for the job result.
    async fn reap(&mut self) {
        let ended: Vec<ChannelId> = self
            .lanes
            .iter()
            .filter(|(_, lane)| lane.task.is_finished())
            .map(|(ch, _)| ch.clone())
            .collect();
        for ch in ended {
            let Some(lane) = self.lanes.remove(&ch) else {
                continue;
            };
            let result = lane
                .task
                .await
                .unwrap_or(Err(EngineError::Internal("lane task failed")));
            if let Err(err) = result {
                tracing::info!(download_id = %self.id, error = %err, "channel left the download");
                self.benched.insert(ch);
                self.last_err = Some(err);
            }
        }
    }

    /// No lane left: fail now, unless a backup waits behind a main whose failure its health check
    /// has not seen yet; then wait up to one health round for eligibility to move. With every
    /// channel at its data cap it waits: the caps task moves the item to `waiting`/`dataCap`.
    fn give_up(&mut self) -> bool {
        if !self.lanes.is_empty() || all_capped(self.engine, &self.item_channels) {
            self.idle_since = None;
            return false;
        }
        let since = *self.idle_since.get_or_insert_with(Instant::now);
        let timing = self.engine.timing();
        let round = timing.health + timing.health_timeout;
        !backup_held(self.engine, &self.item_channels) || since.elapsed() >= round
    }

    /// Lanes follow the channels the item may use now; a sequential run keeps to one channel.
    /// A benched channel that left the eligible set gets a fresh chance when it returns.
    fn balance(&mut self) {
        let eligible = desired_channels(self.engine, &self.item_channels);
        self.benched.retain(|ch| eligible.contains(ch));
        // A channel at its cap stops before the caps task updates eligibility (L04).
        let ledger = &self.engine.ledger;
        let desired: Vec<ChannelId> = eligible
            .into_iter()
            .filter(|ch| !self.benched.contains(ch) && !ledger.is_stopped(ch))
            .collect();
        self.retire(&desired);
        let room = if self.job.is_ranged() {
            usize::MAX
        } else {
            usize::from(self.lanes.is_empty())
        };
        let new: Vec<ChannelId> = desired
            .into_iter()
            .filter(|ch| !self.lanes.contains_key(ch))
            .take(room)
            .collect();
        self.offer_channels(&new);
        for ch in new {
            self.spawn_lane(ch);
        }
        self.release_idle_channels();
    }

    /// Tells the endpoints which channels carry the run and what each can reach; before a new lane
    /// starts, or it would find no address to use.
    fn offer_channels(&self, new: &[ChannelId]) {
        let registry = self.engine.channels.registry();
        let carrying = registry
            .entries()
            .map(|e| &e.channel)
            .filter(|c| self.lanes.contains_key(&c.id) || new.contains(&c.id));
        let families = carrying.map(|c| {
            let families = Families {
                ipv4: c.ipv4.is_some(),
                ipv6: c.ipv6.is_some(),
            };
            (c.id.clone(), families)
        });
        self.job.endpoints.set_channels(families.collect());
    }

    /// Unwanted lanes on a channel that left by role drain (running ranges finish, FR-056); any other
    /// unwanted lane stops now and its ranges return to the queue.
    /// A drained channel that is wanted again takes new ranges.
    fn retire(&mut self, desired: &[ChannelId]) {
        let mut stop = Vec::new();
        for (ch, lane) in &self.lanes {
            let wanted = desired.contains(ch);
            if wanted || can_finish(self.engine, ch) {
                lane.shared.set_draining(!wanted);
            } else {
                stop.push(ch.clone());
            }
        }
        for ch in stop {
            if let Some(lane) = self.lanes.remove(&ch) {
                lane.task.abort();
            }
        }
    }

    fn spawn_lane(&mut self, channel: ChannelId) {
        let client = client_for(self.engine.dialer(), channel.clone());
        let job = self.job.clone();
        let limit = self.engine.connections_per_channel();
        let shared = Arc::new(LaneShared::new(limit, job.opts.auto_tune));
        let task = if job.is_ranged() {
            tokio::spawn(run_lane(job, client, shared.clone()))
        } else {
            tokio::spawn(run_sequential(job, client))
        };
        self.seen.insert(channel.clone());
        self.lanes.insert(channel, LaneTask { task, shared });
    }

    /// Ranges still held by a channel without a lane (stopped or aborted mid-step) go back to the
    /// queue; repeated every tick because an aborted stream may still have taken one last range.
    fn release_idle_channels(&self) {
        for ch in self.seen.iter().filter(|ch| !self.lanes.contains_key(*ch)) {
            self.job.channel_down(ch);
        }
    }

    fn report(&mut self) {
        let at = now_ms();
        let totals = self.job.rx_totals();
        for (ch, total) in &totals {
            let previous = self.last_rx.insert(ch.clone(), *total).unwrap_or(0);
            self.meter.push(ch, total.saturating_sub(previous), at);
        }
        let tick = self.meter.tick(at);
        let channels = totals
            .into_iter()
            .map(|(id, rx_bytes)| {
                let live = tick.channels.iter().find(|c| c.id == id);
                ChannelShare {
                    bps: live.map_or(0, |c| c.bps),
                    share: live.map_or(0.0, |c| c.share),
                    id,
                    rx_bytes,
                }
            })
            .collect();
        let done = self.job.done_bytes();
        let eta_sec = self
            .job
            .size
            .filter(|_| tick.total_bps > 0)
            .map(|size| size.saturating_sub(done) / tick.total_bps);
        self.engine.stats.report_download(DownloadLive {
            id: self.id.to_owned(),
            bps: tick.total_bps,
            done_bytes: done,
            eta_sec,
            channels,
            peers: None,
            seeds: None,
            up_bps: None,
            checked_bytes: None,
        });
    }

    /// Saves flushed `doneRanges` (sequential runs can't resume, so they save nothing).
    async fn persist(&self) {
        if !self.job.is_ranged() {
            return;
        }
        match self.job.flush().await {
            Ok(done) => {
                self.engine.queue.update(self.id, |r| r.done_ranges = done);
                self.engine.save_item(self.id).await;
            }
            Err(err) => {
                tracing::warn!(download_id = %self.id, error = %err, "progress flush failed")
            }
        }
    }
}
