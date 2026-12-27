//! Speed of one channel and of each of its connections over a time window, from cumulative counters
//! sampled about once per second. Pure: the caller passes the time in.

use std::collections::{BTreeMap, VecDeque};

/// One connection of a channel; a replaced connection comes back under a new id.
pub type ConnId = u64;

/// How often the caller samples.
pub const SAMPLE_EVERY_MS: u64 = 1_000;
/// Samples are kept this long, so no window may be longer.
const KEEP_MS: u64 = 15_000;
/// TCP and TLS setup and slow start say nothing about a connection's speed.
const WARM_UP_MS: u64 = 5_000;
/// A connection that waited this share of a window in our own limiter makes the window gated.
const GATED_PERCENT: u64 = 5;

/// Totals of one connection since it got its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnSample {
    pub id: ConnId,
    pub rx: u64,
    /// Time spent waiting in our limiter, a wait still going on included.
    pub gated_ms: u64,
}

#[derive(Debug, Clone, Copy)]
struct Point {
    at_ms: u64,
    rx: u64,
    gated_ms: u64,
}

#[derive(Debug, Default)]
struct Track {
    first_ms: u64,
    points: VecDeque<Point>,
}

impl Track {
    fn push(&mut self, point: Point) {
        if self.points.is_empty() {
            self.first_ms = point.at_ms;
        }
        self.points.push_back(point);
        // The newest point past the limit stays: it is the base of a full window after a late sample.
        let keep_from = point.at_ms.saturating_sub(KEEP_MS);
        while self.points.get(1).is_some_and(|p| p.at_ms <= keep_from) {
            self.points.pop_front();
        }
    }

    /// The last sample and the latest one at least `window_ms` before it.
    fn window(&self, window_ms: u64) -> Option<(Point, Point)> {
        let last = *self.points.back()?;
        let start = last.at_ms.checked_sub(window_ms)?;
        let base = self.points.iter().rev().find(|p| p.at_ms <= start)?;
        Some((*base, last))
    }

    fn bps(&self, window_ms: u64) -> Option<u64> {
        let (base, last) = self.window(window_ms)?;
        let bytes = last.rx.saturating_sub(base.rx);
        (bytes * 1_000).checked_div(last.at_ms - base.at_ms)
    }

    fn age_ms(&self) -> u64 {
        self.points.back().map_or(0, |p| p.at_ms - self.first_ms)
    }

    /// A connection younger than the window is judged by everything it waited so far.
    fn gated(&self, window_ms: u64) -> bool {
        let total = self.points.back().map_or(0, |p| p.gated_ms);
        let (waited, span) = self.window(window_ms).map_or((total, window_ms), |(b, l)| {
            (l.gated_ms.saturating_sub(b.gated_ms), l.at_ms - b.at_ms)
        });
        waited * 100 >= span * GATED_PERCENT
    }
}

#[derive(Debug, Default)]
pub struct LaneSpeed {
    lane: Track,
    conns: BTreeMap<ConnId, Track>,
}

impl LaneSpeed {
    pub fn new() -> Self {
        Self::default()
    }

    /// `lane_rx` also counts connections that already ended; ids missing in `conns` are forgotten.
    pub fn sample(&mut self, now_ms: u64, lane_rx: u64, conns: &[ConnSample]) {
        let point = |rx, gated_ms| Point {
            at_ms: now_ms,
            rx,
            gated_ms,
        };
        self.lane.push(point(lane_rx, 0));
        self.conns.retain(|id, _| conns.iter().any(|c| c.id == *id));
        for conn in conns {
            let track = self.conns.entry(conn.id).or_default();
            track.push(point(conn.rx, conn.gated_ms));
        }
    }

    /// Bytes per second of the whole channel; `None` until a full window was sampled.
    pub fn lane_bps(&self, window_ms: u64) -> Option<u64> {
        self.lane.bps(window_ms)
    }

    /// Bytes per second of a connection; `None` until it is a warm-up and a full window old.
    pub fn conn_bps(&self, id: ConnId, window_ms: u64) -> Option<u64> {
        let track = self.conns.get(&id)?;
        (track.age_ms() >= WARM_UP_MS + window_ms)
            .then(|| track.bps(window_ms))
            .flatten()
    }

    /// Speed of every connection old enough to be judged.
    pub fn conn_speeds(&self, window_ms: u64) -> Vec<(ConnId, u64)> {
        self.conns
            .keys()
            .filter_map(|id| Some((*id, self.conn_bps(*id, window_ms)?)))
            .collect()
    }

    /// Some connection spent a noticeable part of the window in our limiter: speeds show the limit.
    pub fn gated(&self, window_ms: u64) -> bool {
        self.conns.values().any(|c| c.gated(window_ms))
    }
}
