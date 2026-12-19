//! Sliding-window speed meter per channel and the "×N vs best single channel" gain rule (FR-022).

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use crate::api::{ChannelId, ChannelShare};

/// Speeds average the bytes of the last few seconds so 1 s ticks don't jitter.
pub const SPEED_WINDOW_SECS: i64 = 3;
/// Gain needs at least two channels that carried traffic within this window.
pub const GAIN_WINDOW_MS: i64 = 10_000;
const MS_PER_SEC: i64 = 1_000;

/// One tick's numbers, as `StatsTick` carries them.
#[derive(Debug, Clone, PartialEq)]
pub struct MeterTick {
    pub total_bps: u64,
    /// Sorted by channel id; channels idle for the whole gain window are left out.
    pub channels: Vec<ChannelShare>,
    /// total / best single channel; None unless ≥ 2 channels carried traffic in the gain window.
    pub gain: Option<f64>,
}

/// Byte samples per channel, pushed in time order; times are Unix ms (like `StatsTick.at`).
#[derive(Debug, Clone, Default)]
pub struct Meter {
    samples: BTreeMap<ChannelId, VecDeque<(i64, u64)>>,
}

impl Meter {
    pub fn new() -> Self {
        Self::default()
    }

    /// `bytes` moved over `channel`, observed at `at`. Zero-byte samples are not traffic.
    pub fn push(&mut self, channel: &ChannelId, bytes: u64, at: i64) {
        if bytes == 0 {
            return;
        }
        self.samples
            .entry(channel.clone())
            .or_default()
            .push_back((at, bytes));
    }

    /// Drops samples older than the gain window and computes speeds, shares and gain at `at`.
    pub fn tick(&mut self, at: i64) -> MeterTick {
        self.prune(at);
        let speed_from = at.saturating_sub(SPEED_WINDOW_SECS * MS_PER_SEC);
        let speeds: Vec<(ChannelId, u64)> = self
            .samples
            .iter()
            .map(|(id, s)| (id.clone(), bps(s, speed_from)))
            .collect();
        let total_bps = speeds.iter().map(|(_, b)| *b).fold(0, u64::saturating_add);
        let best = speeds.iter().map(|(_, b)| *b).max().unwrap_or(0);
        let gain = (speeds.len() >= 2 && best > 0).then(|| ratio(total_bps, best));
        let channels = speeds
            .into_iter()
            .map(|(id, bps)| ChannelShare {
                id,
                bps,
                share: ratio(bps, total_bps),
                // Cumulative bytes live in the engine, which fills this in.
                rx_bytes: 0,
            })
            .collect();
        MeterTick {
            total_bps,
            channels,
            gain,
        }
    }

    fn prune(&mut self, at: i64) {
        let keep_from = at.saturating_sub(GAIN_WINDOW_MS);
        for s in self.samples.values_mut() {
            while s.front().is_some_and(|(t, _)| *t <= keep_from) {
                s.pop_front();
            }
        }
        self.samples.retain(|_, s| !s.is_empty());
    }
}

/// Average bytes per second of the samples newer than `from`.
fn bps(samples: &VecDeque<(i64, u64)>, from: i64) -> u64 {
    let bytes: u64 = samples
        .iter()
        .filter(|(t, _)| *t > from)
        .map(|(_, b)| *b)
        .fold(0, u64::saturating_add);
    bytes / SPEED_WINDOW_SECS.unsigned_abs()
}

/// `part / whole`, 0 when `whole` is 0 (never NaN).
fn ratio(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    part as f64 / whole as f64
}
