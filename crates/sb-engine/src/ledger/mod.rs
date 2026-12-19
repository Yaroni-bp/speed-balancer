//! Per-channel byte ledger (ARCHITECTURE §16.3): the one sink caps (and L10 statistics later) read.
//! Fed by HTTP streams, SOCKS tunnels and helper `channelBytes` deltas; saturating `u64` under one lock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use sb_core::api::ChannelId;
use sb_core::ipc::ChannelBytes;
use tokio::sync::Notify;

use crate::net::lock;

#[derive(Debug, Clone, Copy, Default)]
struct Totals {
    rx: u64,
    tx: u64,
    /// Ledger total at which the channel's cap is reached (set by caps); `None` = no cap.
    stop_at: Option<u64>,
}

impl Totals {
    fn sum(&self) -> u64 {
        self.rx.saturating_add(self.tx)
    }

    fn stopped(&self) -> bool {
        self.stop_at.is_some_and(|stop| self.sum() >= stop)
    }
}

#[derive(Debug, Default)]
struct Inner {
    channels: Mutex<HashMap<ChannelId, Totals>>,
    /// Woken when a channel crosses its stop, so caps react at once instead of on the next tick.
    edge: Notify,
    /// Last `channelBytes` value per LUID of the running helper session.
    helper_prev: Mutex<HashMap<u64, (u64, u64)>>,
}

/// Engine handle of the ledger; clones share the same totals.
#[derive(Debug, Clone, Default)]
pub struct Ledger {
    inner: Arc<Inner>,
}

/// Helper counter delta: no previous value → `now`; a smaller value is a re-add (new baseline,
/// delta 0, never negative or huge); else the growth. Per direction, saturating.
pub fn delta(prev: Option<(u64, u64)>, now: (u64, u64)) -> (u64, u64) {
    let Some((prev_rx, prev_tx)) = prev else {
        return now;
    };
    if now.0 < prev_rx || now.1 < prev_tx {
        return (0, 0);
    }
    (now.0 - prev_rx, now.1 - prev_tx)
}

impl Ledger {
    /// Adds bytes to the channel; `true` when the channel is at its cap stop (stop the transfer).
    pub fn record(&self, channel: &str, rx: u64, tx: u64) -> bool {
        let (crossed, stopped) = {
            let mut map = lock(&self.inner.channels);
            let totals = match map.get_mut(channel) {
                Some(totals) => totals,
                None => map.entry(channel.to_owned()).or_default(),
            };
            let before = totals.stopped();
            totals.rx = totals.rx.saturating_add(rx);
            totals.tx = totals.tx.saturating_add(tx);
            let stopped = totals.stopped();
            (stopped && !before, stopped)
        };
        if crossed {
            self.inner.edge.notify_one();
        }
        stopped
    }

    /// The channel is at its cap stop now.
    pub fn is_stopped(&self, channel: &str) -> bool {
        lock(&self.inner.channels)
            .get(channel)
            .is_some_and(Totals::stopped)
    }

    /// Both directions together, since the engine started.
    pub fn total(&self, channel: &str) -> u64 {
        lock(&self.inner.channels)
            .get(channel)
            .map_or(0, Totals::sum)
    }

    /// `(rx, tx)` of the channel since the engine started.
    pub fn rx_tx(&self, channel: &str) -> (u64, u64) {
        lock(&self.inner.channels)
            .get(channel)
            .map_or((0, 0), |t| (t.rx, t.tx))
    }

    /// `(rx, tx)` of every channel since the engine started (L10 statistics read this; stops untouched).
    pub fn snapshot(&self) -> HashMap<ChannelId, (u64, u64)> {
        lock(&self.inner.channels)
            .iter()
            .map(|(id, t)| (id.clone(), (t.rx, t.tx)))
            .collect()
    }

    /// Replaces every stop; channels not listed have none. A stop at or below the current total
    /// stops the channel at once.
    pub fn set_stops(&self, stops: &HashMap<ChannelId, u64>) {
        let mut map = lock(&self.inner.channels);
        for id in stops.keys() {
            if !map.contains_key(id) {
                map.insert(id.clone(), Totals::default());
            }
        }
        for (id, totals) in map.iter_mut() {
            totals.stop_at = stops.get(id).copied();
        }
    }

    /// Resolves after a channel crossed its stop (a stored wake-up counts).
    pub async fn edge(&self) {
        self.inner.edge.notified().await;
    }

    /// Forgets every helper baseline (each `start`: the helper counts from 0 again).
    pub fn reset_helper(&self) {
        lock(&self.inner.helper_prev).clear();
    }

    /// Turns one `pong.channelBytes` into deltas. `luids` = the set the helper was sent; other
    /// LUIDs are ignored, and a LUID the pong omits loses its baseline (re-add counts from 0).
    pub fn record_helper(&self, bytes: &[ChannelBytes], luids: &HashMap<u64, ChannelId>) {
        let mut deltas = Vec::new();
        {
            let mut prev = lock(&self.inner.helper_prev);
            let mut next = HashMap::new();
            for b in bytes {
                let Some(id) = luids.get(&b.luid) else {
                    continue;
                };
                let now = (b.rx, b.tx);
                deltas.push((id.clone(), delta(prev.get(&b.luid).copied(), now)));
                next.insert(b.luid, now);
            }
            *prev = next;
        }
        for (id, (rx, tx)) in deltas {
            self.record(&id, rx, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_never_goes_negative_or_huge() {
        assert_eq!(delta(None, (5, 7)), (5, 7));
        assert_eq!(delta(Some((5, 7)), (8, 7)), (3, 0));
        assert_eq!(delta(Some((5, 7)), (4, 9)), (0, 0));
        assert_eq!(delta(Some((u64::MAX, 0)), (0, 0)), (0, 0));
    }

    #[test]
    fn stop_trips_once_and_record_saturates() {
        let ledger = Ledger::default();
        ledger.record("a", 10, 0);
        ledger.set_stops(&HashMap::from([("a".to_owned(), 15)]));
        assert!(!ledger.record("a", 4, 0));
        assert!(ledger.record("a", 0, 1));
        assert!(ledger.is_stopped("a"));
        ledger.record("a", u64::MAX, u64::MAX);
        assert_eq!(ledger.total("a"), u64::MAX);
        ledger.set_stops(&HashMap::new());
        assert!(!ledger.is_stopped("a"));
    }
}
