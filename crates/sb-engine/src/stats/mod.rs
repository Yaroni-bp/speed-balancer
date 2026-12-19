//! 1 s stats ticker → `stats:tick` (FR-022): channel speeds from adapter counters, per-download numbers
//! reported by the download jobs. Ticks while anything moves, then one final zero tick.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use sb_core::api::{ChannelId, DownloadId, DownloadLive, StatsTick};
use sb_core::flow::weights::counter_rate;
use sb_core::stats::Meter;
use tokio::time::MissedTickBehavior;

use crate::engine::{Engine, now_ms};
use crate::platform::{Counters, EngineEvent};

#[derive(Default)]
struct State {
    meter: Meter,
    /// Last counter reading per channel (first reading is only a baseline).
    last_rx: HashMap<ChannelId, u64>,
    /// Bytes received per channel since start or the last `reset_received`.
    received: HashMap<ChannelId, u64>,
    downloads: BTreeMap<DownloadId, DownloadLive>,
    moving: bool,
    /// Time of the previous `step` (ms).
    last_at: Option<i64>,
    /// Adapter rx bytes/s per channel since the previous `step` (System-wide weights, D28).
    rates: Vec<(ChannelId, u64)>,
    /// The open drawer's item (`download_focus`); its live data rides on each tick.
    focus: Option<DownloadId>,
}

impl State {
    /// Adds the counter deltas to the meter and the totals and records each channel's rate.
    fn read(&mut self, readings: Vec<(ChannelId, Counters)>, at: i64) {
        // A channel that was not read (deselected, gone) starts a fresh baseline when it returns.
        self.last_rx
            .retain(|id, _| readings.iter().any(|(r, _)| r == id));
        let elapsed = self.last_at.replace(at).map_or(0, |p| at - p);
        self.rates.clear();
        for (id, counters) in readings {
            let previous = self.last_rx.insert(id.clone(), counters.rx_bytes);
            // A counter that went backwards (adapter reset) counts as no traffic and gives no rate.
            let delta = previous.map_or(0, |p| counters.rx_bytes.saturating_sub(p));
            if let Some(rate) = previous.and_then(|p| counter_rate(p, counters.rx_bytes, elapsed)) {
                self.rates.push((id.clone(), rate));
            }
            *self.received.entry(id.clone()).or_default() += delta;
            self.meter.push(&id, delta, at);
        }
    }
}

/// Shared stats state; download jobs report into it, the ticker reads it.
#[derive(Default)]
pub struct Stats {
    state: Mutex<State>,
}

impl Stats {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Latest numbers of a downloading/seeding item (replaces the previous report).
    pub fn report_download(&self, live: DownloadLive) {
        self.state().downloads.insert(live.id.clone(), live);
    }

    /// The item stopped moving (paused, completed, removed).
    pub fn clear_download(&self, id: &str) {
        self.state().downloads.remove(id);
    }

    pub(crate) fn set_focus(&self, id: Option<DownloadId>) {
        self.state().focus = id;
    }

    pub(crate) fn focus(&self) -> Option<DownloadId> {
        self.state().focus.clone()
    }

    /// `rxBytes` restarts from zero (session start).
    pub fn reset_received(&self) {
        self.state().received.clear();
    }

    /// Per-channel adapter rx rates (bytes/s) of the last `step`, taken once.
    pub(crate) fn take_rates(&self) -> Vec<(ChannelId, u64)> {
        std::mem::take(&mut self.state().rates)
    }

    /// One tick from fresh counter readings; `None` while nothing moves (after the final zero tick).
    pub fn step(&self, readings: Vec<(ChannelId, Counters)>, at: i64) -> Option<StatsTick> {
        let mut s = self.state();
        s.read(readings, at);
        let mut tick = s.meter.tick(at);
        for share in &mut tick.channels {
            share.rx_bytes = s.received.get(&share.id).copied().unwrap_or(0);
        }
        let downloads: Vec<DownloadLive> = s.downloads.values().cloned().collect();
        let moving = tick.total_bps > 0 || downloads.iter().any(|d| d.bps > 0);
        let was_moving = std::mem::replace(&mut s.moving, moving);
        (moving || was_moving).then_some(StatsTick {
            at,
            total_bps: tick.total_bps,
            gain: tick.gain,
            channels: tick.channels,
            downloads,
            focus: None,
        })
    }
}

/// Reads counters of the selected present channels every `timing.stats_tick`.
pub(crate) async fn run_ticker(engine: Arc<Engine>) {
    let mut interval = tokio::time::interval(engine.timing().stats_tick);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let ids = engine.channels.registry().selected_present();
        let net = engine.platform.net.clone();
        let read = move || {
            ids.into_iter()
                .filter_map(|id| net.counters(&id).map(|c| (id, c)))
                .collect::<Vec<_>>()
        };
        let Ok(readings) = tokio::task::spawn_blocking(read).await else {
            continue;
        };
        if let Some(mut tick) = engine.stats.step(readings, now_ms()) {
            // Built outside the stats lock: it reads the http, torrent and SOCKS state.
            if let Some(id) = engine.stats.focus() {
                tick.focus = engine.focus_live(&id).await;
            }
            engine.emit(EngineEvent::StatsTick(tick));
        }
        engine.session.feed_rates(&engine.stats.take_rates());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(id: &str, rx: u64) -> (ChannelId, Counters) {
        (
            id.to_owned(),
            Counters {
                rx_bytes: rx,
                tx_bytes: 0,
            },
        )
    }

    #[test]
    fn ticks_while_moving_then_one_zero_tick() {
        let stats = Stats::default();
        assert!(
            stats.step(vec![reading("a", 100)], 1_000).is_none(),
            "baseline only"
        );
        let t = stats.step(vec![reading("a", 3_100)], 2_000).unwrap();
        assert_eq!((t.total_bps, t.channels[0].rx_bytes), (1_000, 3_000));
        // Speed averages 3 s: still moving until the sample leaves the window.
        assert!(stats.step(vec![reading("a", 3_100)], 3_000).is_some());
        assert!(stats.step(vec![reading("a", 3_100)], 4_000).is_some());
        let last = stats.step(vec![reading("a", 3_100)], 5_000).unwrap();
        assert_eq!(last.total_bps, 0);
        assert!(stats.step(vec![reading("a", 3_100)], 6_000).is_none());
        stats.reset_received();
        let t = stats.step(vec![reading("a", 4_100)], 7_000).unwrap();
        assert_eq!(t.channels[0].rx_bytes, 1_000);
    }

    #[test]
    fn a_channel_back_from_deselection_does_not_spike() {
        let stats = Stats::default();
        stats.step(vec![reading("a", 100)], 1_000);
        stats.step(Vec::new(), 2_000);
        assert!(stats.step(vec![reading("a", 9_000_000)], 3_000).is_none());
    }
}
