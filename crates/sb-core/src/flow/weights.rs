//! System-wide channel weights from the session's own traffic (ARCHITECTURE D28, helper-pipe.md §Weights):
//! equal until every healthy channel is measured under load, then a decaying average with a max/10 floor.

#[cfg(test)]
#[path = "weights_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::api::ChannelId;
use crate::ipc::MAX_WEIGHT;

/// Weight of every channel until all healthy ones are measured.
pub const EQUAL_WEIGHT: u32 = 1_000;
/// A one-second sample counts as "under load" from this adapter rx rate.
pub const LOADED_BPS: u64 = 256 * 1024;
/// Loaded samples a channel needs before its own estimate is used.
pub const MIN_LOADED_SAMPLES: u32 = 10;
/// EWMA half-life in one-second samples (30 s).
pub const HALF_LIFE_SAMPLES: f64 = 30.0;
/// At most one weight resend per this interval.
pub const RESEND_INTERVAL: Duration = Duration::from_secs(10);
/// No channel gets less than 1/FLOOR_DIVISOR of the largest weight, so none starves.
const FLOOR_DIVISOR: u32 = 10;
/// Weight unit: 1 KiB/s.
const WEIGHT_UNIT_BPS: f64 = 1024.0;
/// Faster than any real adapter: such a "rate" is a counter glitch and the sample is dropped.
const MAX_PLAUSIBLE_BPS: u64 = 16 * 1024 * 1024 * 1024;
/// Bound on remembered channels (adapters come and go during a session).
const MAX_TRACKED: usize = 64;
const MS_PER_SEC: u128 = 1_000;

/// Bytes/s between two adapter rx counter readings; `None` (sample dropped) when the counter went
/// backwards (reset, wrap) or no time passed.
pub fn counter_rate(previous: u64, current: u64, elapsed_ms: i64) -> Option<u64> {
    let delta = current.checked_sub(previous)?;
    let elapsed = u128::try_from(elapsed_ms).ok().filter(|&ms| ms > 0)?;
    let rate = u128::from(delta) * MS_PER_SEC / elapsed;
    Some(u64::try_from(rate).unwrap_or(u64::MAX))
}

#[derive(Default)]
struct Estimate {
    loaded: u32,
    /// KiB/s.
    ewma: f64,
}

impl Estimate {
    fn measured(&self) -> bool {
        self.loaded >= MIN_LOADED_SAMPLES
    }
}

/// One per System-wide session; created at session start so pre-session traffic never counts.
pub struct WeightEstimator {
    channels: HashMap<ChannelId, Estimate>,
    /// Output of the last `weights` call (what `needs_resend` compares).
    current: Vec<u32>,
    measured: bool,
    sent_measured: bool,
    last_sent: Option<Instant>,
}

impl Default for WeightEstimator {
    fn default() -> Self {
        Self::new()
    }
}

impl WeightEstimator {
    pub fn new() -> Self {
        Self {
            channels: HashMap::new(),
            current: Vec::new(),
            measured: false,
            sent_measured: false,
            last_sent: None,
        }
    }

    /// One one-second rx rate sample of `channel`; samples below [`LOADED_BPS`] are ignored.
    pub fn feed(&mut self, channel: &str, rx_bps: u64) {
        if !(LOADED_BPS..=MAX_PLAUSIBLE_BPS).contains(&rx_bps) {
            return;
        }
        if !self.channels.contains_key(channel) && self.channels.len() >= MAX_TRACKED {
            return;
        }
        let kib = rx_bps as f64 / WEIGHT_UNIT_BPS;
        let est = self.channels.entry(channel.to_owned()).or_default();
        let next = if est.loaded == 0 {
            kib
        } else {
            let alpha = 1.0 - 0.5_f64.powf(1.0 / HALF_LIFE_SAMPLES);
            est.ewma + alpha * (kib - est.ewma)
        };
        if next.is_finite() {
            est.ewma = next;
            est.loaded = est.loaded.saturating_add(1);
        }
    }

    /// Weights for `channels` (id, healthy) in that order: all [`EQUAL_WEIGHT`] until every healthy
    /// channel is measured; then each measured estimate in KiB/s, clamped, floored at max/10.
    /// A channel without its own estimate (unhealthy, never measured) gets the floor.
    pub fn weights(&mut self, channels: &[(ChannelId, bool)]) -> Vec<u32> {
        let is_measured = |id: &ChannelId| self.channels.get(id).is_some_and(Estimate::measured);
        let mut healthy = channels.iter().filter(|(_, ok)| *ok).map(|(id, _)| id);
        let measured = healthy.next().is_some_and(is_measured) && healthy.all(is_measured);
        self.measured = measured;
        self.current = if measured {
            self.measured_weights(channels)
        } else {
            vec![EQUAL_WEIGHT; channels.len()]
        };
        self.current.clone()
    }

    fn measured_weights(&self, channels: &[(ChannelId, bool)]) -> Vec<u32> {
        let raw: Vec<u32> = channels
            .iter()
            .map(|(id, _)| match self.channels.get(id) {
                Some(est) if est.measured() => to_weight(est.ewma),
                _ => 0,
            })
            .collect();
        let floor = (raw.iter().copied().max().unwrap_or(0) / FLOOR_DIVISOR).max(1);
        raw.into_iter().map(|w| w.max(floor)).collect()
    }

    /// True (and counted as sent at `now`) when the last `weights` output differs from `last_sent`
    /// by more than 25 % on any channel or switched from equal to measured; at most once per
    /// [`RESEND_INTERVAL`].
    pub fn needs_resend(&mut self, last_sent: &[u32], now: Instant) -> bool {
        let due = self
            .last_sent
            .is_none_or(|at| now.saturating_duration_since(at) >= RESEND_INTERVAL);
        if !due {
            return false;
        }
        let switched = self.measured && !self.sent_measured;
        let drifted = last_sent.len() != self.current.len()
            || last_sent
                .iter()
                .zip(&self.current)
                .any(|(&a, &b)| drifted(a, b));
        if !(switched || drifted) {
            return false;
        }
        self.mark_sent(now);
        true
    }

    /// The last `weights` output was sent at `now` (session start, channel set change).
    pub fn mark_sent(&mut self, now: Instant) {
        self.last_sent = Some(now);
        self.sent_measured = self.measured;
    }
}

/// Relative change above 25 % of the old weight (old ≥ 1 by validation).
fn drifted(old: u32, new: u32) -> bool {
    u64::from(old.abs_diff(new)) * 4 > u64::from(old)
}

/// KiB/s → weight; `as` saturates (NaN → 0), then clamped to the wire range.
fn to_weight(kib: f64) -> u32 {
    (kib.round() as u32).clamp(1, MAX_WEIGHT)
}
