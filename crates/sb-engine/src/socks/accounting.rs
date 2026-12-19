//! Tunnel accounting: open tunnels and bytes per channel, shared by the SOCKS server and the torrent engine.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use sb_core::api::ChannelId;

use crate::ledger::Ledger;
use crate::net::lock;

#[derive(Debug, Default)]
struct Counters {
    open: AtomicU32,
    rx: AtomicU64,
    tx: AtomicU64,
}

/// One channel's totals at a point in time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelTally {
    pub open: u32,
    /// Bytes from the remote side (download).
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Per-channel tunnel counters; totals only grow (open count goes up and down). Bytes also go to
/// the engine ledger (caps, both sessions, both directions).
#[derive(Debug, Default)]
pub struct Tunnels {
    channels: Mutex<HashMap<ChannelId, Arc<Counters>>>,
    ledger: Ledger,
}

impl Tunnels {
    pub fn with_ledger(ledger: Ledger) -> Self {
        Self {
            channels: Mutex::default(),
            ledger,
        }
    }

    fn map(&self) -> MutexGuard<'_, HashMap<ChannelId, Arc<Counters>>> {
        lock(&self.channels)
    }

    /// Picks a channel from the current open counts and registers the tunnel in one step,
    /// so concurrent connects see each other's choice.
    pub fn open(
        &self,
        pick: impl FnOnce(&HashMap<ChannelId, u32>) -> Option<ChannelId>,
    ) -> Option<TunnelGuard> {
        let mut map = self.map();
        let counts = map
            .iter()
            .map(|(id, c)| (id.clone(), c.open.load(Ordering::Relaxed)))
            .collect();
        let channel = pick(&counts)?;
        let counters = map.entry(channel.clone()).or_default().clone();
        counters.open.fetch_add(1, Ordering::Relaxed);
        let ledger = self.ledger.clone();
        Some(TunnelGuard {
            channel,
            counters,
            ledger,
        })
    }

    pub fn snapshot(&self) -> HashMap<ChannelId, ChannelTally> {
        self.map()
            .iter()
            .map(|(id, c)| {
                let tally = ChannelTally {
                    open: c.open.load(Ordering::Relaxed),
                    rx_bytes: c.rx.load(Ordering::Relaxed),
                    tx_bytes: c.tx.load(Ordering::Relaxed),
                };
                (id.clone(), tally)
            })
            .collect()
    }
}

/// One open tunnel on one channel; dropping it closes the tunnel in the counts.
#[derive(Debug)]
pub struct TunnelGuard {
    channel: ChannelId,
    counters: Arc<Counters>,
    ledger: Ledger,
}

impl TunnelGuard {
    pub fn channel(&self) -> &ChannelId {
        &self.channel
    }

    /// `true` when the channel is at its data cap (the tunnel must close).
    pub(crate) fn add_rx(&self, bytes: u64) -> bool {
        self.counters.rx.fetch_add(bytes, Ordering::Relaxed);
        self.ledger.record(&self.channel, bytes, 0)
    }

    /// `true` when the channel is at its data cap (the tunnel must close).
    pub(crate) fn add_tx(&self, bytes: u64) -> bool {
        self.counters.tx.fetch_add(bytes, Ordering::Relaxed);
        self.ledger.record(&self.channel, 0, bytes)
    }

    pub(crate) fn capped(&self) -> bool {
        self.ledger.is_stopped(&self.channel)
    }
}

impl Drop for TunnelGuard {
    fn drop(&mut self) {
        self.counters.open.fetch_sub(1, Ordering::Relaxed);
    }
}
