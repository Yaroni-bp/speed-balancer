//! Which connection of a channel is so much slower than the others that a new one is worth the
//! redial (FR-079). One `SlowRule` per channel and run.

use std::collections::VecDeque;

use super::speed::{ConnId, LaneSpeed};

const WINDOW_MS: u64 = 10_000;
/// Other connections old enough to compare with.
const MIN_PEERS: usize = 2;
/// Slow = below this share of the peers' lower median.
const SLOW_PERCENT: u64 = 25;
/// Below this median the whole channel is slow and a new connection would not help.
const MIN_MEDIAN_BPS: u64 = 64 * 1024;
const COOLDOWN_MS: u64 = 20_000;
const CAP: usize = 5;
const CAP_WINDOW_MS: u64 = 10 * 60 * 1_000;
/// After a 429/503 the server does not want new connections.
const THROTTLE_QUIET_MS: u64 = 60_000;

#[derive(Debug, Default)]
pub struct SlowRule {
    /// Times of the replacements within the cap window, oldest first.
    replaced: VecDeque<u64>,
    throttled_ms: Option<u64>,
}

impl SlowRule {
    /// The server answered 429 or 503 on this channel.
    pub fn on_throttled(&mut self, now_ms: u64) {
        self.throttled_ms = Some(now_ms);
    }

    /// The connection to replace now, counted as replaced. The caller asks only while the lane is
    /// filling and work is queued.
    pub fn pick(&mut self, now_ms: u64, speed: &LaneSpeed) -> Option<ConnId> {
        if self.holds_still(now_ms) || speed.gated(WINDOW_MS) {
            return None;
        }
        let id = slowest(speed)?;
        self.replaced.push_back(now_ms);
        Some(id)
    }

    fn holds_still(&mut self, now_ms: u64) -> bool {
        let within = |at: u64, span: u64| now_ms.saturating_sub(at) < span;
        self.replaced.retain(|at| within(*at, CAP_WINDOW_MS));
        self.replaced.len() >= CAP
            || self
                .replaced
                .back()
                .is_some_and(|t| within(*t, COOLDOWN_MS))
            || self
                .throttled_ms
                .is_some_and(|t| within(t, THROTTLE_QUIET_MS))
    }
}

fn slowest(speed: &LaneSpeed) -> Option<ConnId> {
    let mut speeds = speed.conn_speeds(WINDOW_MS);
    speeds.sort_unstable_by_key(|(_, bps)| *bps);
    let ((id, bps), peers) = speeds.split_first()?;
    if peers.len() < MIN_PEERS {
        return None;
    }
    let (_, median) = peers[(peers.len() - 1) / 2];
    (median >= MIN_MEDIAN_BPS && bps * 100 < median * SLOW_PERCENT).then_some(*id)
}

#[cfg(test)]
mod tests {
    use super::super::speed::ConnSample;
    use super::*;

    const KIB: u64 = 1024;
    const TEN_MIN_SECS: u64 = 600;

    /// Runs one connection per rate, one sample per second; a replacement keeps its slot's rate.
    /// Returns the seconds at which a connection was replaced and its slot.
    fn replacements(rates: &[u64], gated_ms_per_sec: u64, secs: u64) -> Vec<(u64, usize)> {
        let (mut speed, mut rule) = (LaneSpeed::new(), SlowRule::default());
        let fresh = |id| ConnSample {
            id,
            rx: 0,
            gated_ms: 0,
        };
        let mut conns: Vec<ConnSample> = (0..rates.len() as u64).map(fresh).collect();
        let (mut lane_rx, mut next_id) = (0, rates.len() as u64);
        let mut replaced = Vec::new();
        for sec in 0..=secs {
            speed.sample(sec * 1_000, lane_rx, &conns);
            if let Some(id) = rule.pick(sec * 1_000, &speed) {
                let slot = conns.iter().position(|c| c.id == id).unwrap();
                replaced.push((sec, slot));
                conns[slot] = fresh(next_id);
                next_id += 1;
            }
            for (conn, rate) in conns.iter_mut().zip(rates) {
                conn.rx += rate;
                conn.gated_ms += gated_ms_per_sec;
                lane_rx += rate;
            }
        }
        replaced
    }

    #[test]
    fn a_uniformly_slow_channel_is_left_alone() {
        for unit in [KIB, 80 * KIB] {
            let rates = [unit, unit * 5 / 4, unit * 3 / 2, unit * 2];
            assert_eq!(replacements(&rates, 0, TEN_MIN_SECS), []);
        }
    }

    #[test]
    fn a_channel_held_back_by_our_limiter_is_left_alone() {
        let rates = [10 * KIB, 200 * KIB, 200 * KIB, 200 * KIB];
        assert_eq!(replacements(&rates, 50, TEN_MIN_SECS), []);
        assert!(!replacements(&rates, 49, TEN_MIN_SECS).is_empty());
    }

    #[test]
    fn a_connection_far_below_its_peers_is_replaced_within_cooldown_and_cap() {
        let rates = [200 * KIB, 49 * KIB, 200 * KIB, 400 * KIB];
        let expected = [15, 35, 55, 75, 95, 615].map(|sec| (sec, 1));
        assert_eq!(replacements(&rates, 0, 15 + TEN_MIN_SECS), expected);

        let at_a_quarter = [200 * KIB, 50 * KIB, 200 * KIB, 400 * KIB];
        assert_eq!(replacements(&at_a_quarter, 0, TEN_MIN_SECS), []);
    }
}
