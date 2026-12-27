//! Looks for the connection count at which a channel stops getting faster (FR-076): a few more
//! connections are kept only while the channel's speed grows with them. One `Tuner` per lane.

use super::StreamCtl;
use super::speed::LaneSpeed;

/// Connections a tuned channel starts with.
pub const START_STREAMS: u8 = 4;
const STEP: u8 = 2;
/// Baseline and measurement window.
const WINDOW_MS: u64 = 5_000;
/// New connections need this long before their speed counts.
const SETTLE_MS: u64 = 3_000;
/// A step is kept from this share of the baseline on.
const KEEP_PERCENT: u64 = 110;
/// Pause after a step back and after a 429/503.
const REST_MS: u64 = 60_000;

/// What the lane looks like at a tick.
#[derive(Debug, Clone, Copy)]
pub struct LaneState {
    pub now_ms: u64,
    pub running: usize,
    /// On hold, draining, capped or without queued work: more connections would prove nothing.
    pub blocked: bool,
}

#[derive(Debug, Clone, Copy)]
struct Probe {
    from: u8,
    count: u8,
    baseline_bps: u64,
}

/// Changes only the tuned count of a `StreamCtl`; does nothing for one that is not tuned.
#[derive(Debug, Default)]
pub struct Tuner {
    probe: Option<Probe>,
    /// Since when as many streams run as wanted.
    steady_since: Option<u64>,
    rest_until: u64,
}

impl Tuner {
    /// A step is being measured, so nothing else may change the connections.
    pub fn probing(&self) -> bool {
        self.probe.is_some()
    }

    /// A connection was replaced: speeds measured before do not count.
    pub fn restart_baseline(&mut self) {
        self.steady_since = None;
    }

    /// The server answered 429/503; `StreamCtl::on_throttled` sets the count, so no step back here.
    pub fn on_throttled(&mut self, now_ms: u64) {
        self.probe = None;
        self.rest(now_ms);
    }

    /// Called right after each `speed.sample`.
    pub fn tick(&mut self, ctl: &mut StreamCtl, lane: LaneState, speed: &LaneSpeed) {
        let now_ms = lane.now_ms;
        if ctl.tuned.is_none() {
            return;
        }
        // A lowered limit also lowers the own target.
        let cut = self.probe.is_some_and(|p| ctl.target < p.count);
        if lane.blocked || cut || speed.gated(WINDOW_MS) {
            self.steady_since = None;
            self.step_back(now_ms, ctl);
            return;
        }
        if lane.running != usize::from(ctl.target()) {
            self.steady_since = None;
            return;
        }
        if !self.measured(now_ms) {
            return;
        }
        let Some(bps) = speed.lane_bps(WINDOW_MS) else {
            return;
        };
        if self
            .probe
            .is_some_and(|p| bps * 100 < p.baseline_bps * KEEP_PERCENT)
        {
            self.step_back(now_ms, ctl);
            return;
        }
        self.probe = None;
        self.step_up(ctl, bps);
    }

    /// The running count was steady for the whole time the current phase needs.
    fn measured(&mut self, now_ms: u64) -> bool {
        let since = *self.steady_since.get_or_insert(now_ms);
        let needed = if self.probing() {
            SETTLE_MS + WINDOW_MS
        } else {
            WINDOW_MS
        };
        now_ms >= self.rest_until && now_ms.saturating_sub(since) >= needed
    }

    fn step_up(&mut self, ctl: &mut StreamCtl, baseline_bps: u64) {
        let from = ctl.target();
        let count = from.saturating_add(STEP).min(ctl.limit);
        // Any speed passes against a baseline of zero.
        if count == from || ctl.target < count || baseline_bps == 0 {
            return;
        }
        ctl.set_tuned(count);
        self.steady_since = None;
        self.probe = Some(Probe {
            from,
            count,
            baseline_bps,
        });
    }

    fn step_back(&mut self, now_ms: u64, ctl: &mut StreamCtl) {
        if let Some(probe) = self.probe.take() {
            ctl.set_tuned(probe.from);
            self.rest(now_ms);
        }
    }

    fn rest(&mut self, now_ms: u64) {
        self.steady_since = None;
        self.rest_until = now_ms + REST_MS;
    }
}

#[cfg(test)]
mod tests {
    use super::super::speed::ConnSample;
    use super::*;

    const LIMIT: u8 = 9;
    const PER_CONN: u64 = 100 * 1024;

    /// A channel on which every connection up to `useful` adds `PER_CONN`.
    struct Sim {
        ctl: StreamCtl,
        tuner: Tuner,
        speed: LaneSpeed,
        conn: ConnSample,
        useful: u8,
        gated_ms_per_sec: u64,
        sec: u64,
    }

    impl Sim {
        fn new(useful: u8) -> Self {
            let conn = ConnSample {
                id: 0,
                rx: 0,
                gated_ms: 0,
            };
            Self {
                ctl: StreamCtl::auto_tuned(LIMIT),
                tuner: Tuner::default(),
                speed: LaneSpeed::new(),
                conn,
                useful,
                gated_ms_per_sec: 0,
                sec: 0,
            }
        }

        /// One tick per second before `end`; returns the seconds at which the target changed.
        fn run_until(&mut self, end: u64) -> Vec<(u64, u8)> {
            let mut changes = Vec::new();
            while self.sec < end {
                let (now_ms, before) = (self.sec * 1_000, self.ctl.target());
                self.speed.sample(now_ms, self.conn.rx, &[self.conn]);
                let lane = LaneState {
                    now_ms,
                    running: usize::from(before),
                    blocked: false,
                };
                self.tuner.tick(&mut self.ctl, lane, &self.speed);
                let target = self.ctl.target();
                if target != before {
                    changes.push((self.sec, target));
                }
                self.conn.rx += u64::from(target.min(self.useful)) * PER_CONN;
                self.conn.gated_ms += self.gated_ms_per_sec;
                self.sec += 1;
            }
            changes
        }
    }

    #[test]
    fn grows_while_the_speed_grows_and_never_above_the_limit() {
        let mut sim = Sim::new(u8::MAX);
        assert_eq!(sim.ctl.target(), START_STREAMS);
        assert_eq!(sim.run_until(300), [(5, 6), (14, 8), (23, LIMIT)]);
    }

    #[test]
    fn steps_back_when_more_connections_bring_nothing_and_tries_again_later() {
        let mut sim = Sim::new(6);
        let expected = [(5, 6), (14, 8), (23, 6), (83, 8), (92, 6)];
        assert_eq!(sim.run_until(100), expected);
    }

    #[test]
    fn a_429_halves_the_effective_count_and_blocks_probing() {
        let mut sim = Sim::new(u8::MAX);
        assert_eq!(sim.run_until(8), [(5, 6)]);
        sim.tuner.on_throttled(8_000);
        sim.ctl.on_throttled(429);
        assert_eq!(sim.ctl.target(), 3);
        for _ in 0..100 {
            sim.ctl.on_ok();
        }
        assert_eq!(sim.ctl.target(), 3);
        assert_eq!(sim.run_until(69), [(68, 5)]);
    }

    #[test]
    fn no_step_while_our_limiter_holds_the_channel_back() {
        let mut sim = Sim::new(u8::MAX);
        sim.gated_ms_per_sec = 50;
        assert_eq!(sim.run_until(300), []);
    }
}
