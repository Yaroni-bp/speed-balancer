//! L11 + L03 speed limits (ARCHITECTURE §16.1, D25): governor gates per channel and global, on the
//! app's own byte paths (HTTP worker reads, SOCKS download direction). The helper gates System-wide.

mod gate;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use sb_core::api::{AppError, Channel, ChannelId, ChannelLimitReq, SpeedLimit};
use sb_core::settings::LIMIT_BPS;

use crate::engine::Engine;
use crate::net::{read, write};
use crate::store::ChannelsFile;
use gate::Gate;

/// Whose bytes these are: the global limit counts only the app's own downloads (FR-053).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTraffic {
    /// HTTP job or the download torrent session: channel gate, then global gate.
    Download,
    /// Seeding session tunnels: channel gate only (A22).
    Seed,
}

type Slot = RwLock<Option<Arc<Gate>>>;

#[derive(Default)]
struct Inner {
    global: Slot,
    channels: RwLock<HashMap<ChannelId, Arc<Gate>>>,
}

/// Cheap clone handle; a limit change swaps the gate, and waiting callers pick it up at the next
/// chunk, so a change applies within 2 s without touching connections.
#[derive(Clone, Default)]
pub struct RateGates {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RateGates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RateGates").finish_non_exhaustive()
    }
}

/// Validated stored limit → bytes/s, or `None` when off.
pub fn global_bps(limit: &SpeedLimit) -> Option<u64> {
    limit.enabled.then_some(limit.bytes_per_sec)
}

/// Same rate keeps the old gate (and its spent burst); otherwise a fresh one, or none.
fn replace(current: Option<&Arc<Gate>>, bps: Option<u64>) -> Option<Option<Arc<Gate>>> {
    if current.map(|g| g.bps()) == bps {
        return None;
    }
    Some(bps.and_then(Gate::new).map(Arc::new))
}

impl RateGates {
    /// Gates from the stored settings and `channels.json` (values already sanitized on load).
    pub fn from_stored(speed_limit: &SpeedLimit, prefs: &ChannelsFile) -> Self {
        let gates = Self::default();
        gates.set_global(global_bps(speed_limit));
        for (id, p) in &prefs.channels {
            gates.set_channel(id.clone(), p.limit_bps);
        }
        gates
    }

    pub fn set_global(&self, bps: Option<u64>) {
        let mut slot = write(&self.inner.global);
        if let Some(next) = replace(slot.as_ref(), bps) {
            *slot = next;
        }
    }

    pub fn set_channel(&self, id: ChannelId, bps: Option<u64>) {
        let mut map = write(&self.inner.channels);
        match replace(map.get(&id), bps) {
            Some(Some(gate)) => {
                map.insert(id, gate);
            }
            Some(None) => {
                map.remove(&id);
            }
            None => {}
        }
    }

    fn global(&self) -> Option<Arc<Gate>> {
        read(&self.inner.global).clone()
    }

    fn channel(&self, id: &ChannelId) -> Option<Arc<Gate>> {
        read(&self.inner.channels).get(id).cloned()
    }

    /// Pays for `bytes` already read on `channel`: waits on the channel gate, then (app downloads only)
    /// on the global gate. Returns at once when no limit is set.
    pub async fn acquire(&self, channel: &ChannelId, bytes: u64, traffic: AppTraffic) {
        pay(|| self.channel(channel), bytes).await;
        if traffic == AppTraffic::Download {
            pay(|| self.global(), bytes).await;
        }
    }
}

/// Waits chunk by chunk, re-reading the slot between chunks: a removed gate stops the wait, a
/// swapped one takes over the rest of the debt.
async fn pay(slot: impl Fn() -> Option<Arc<Gate>>, bytes: u64) {
    let Some(mut gate) = slot() else {
        return;
    };
    let mut owed = gate.owe(bytes);
    while owed > 0 {
        owed = gate.take_chunk(owed).await;
        if owed == 0 {
            return;
        }
        match slot() {
            Some(next) => gate = next,
            None => return,
        }
    }
}

impl Engine {
    /// FR-054: validates, persists `limitBps` by adapter GUID, swaps the gate, emits `channels:changed`.
    /// A running System-wide session resends its spec from the watcher (one `update`).
    pub async fn channel_set_limit(&self, req: ChannelLimitReq) -> Result<Channel, AppError> {
        if req
            .bytes_per_sec
            .is_some_and(|bps| !LIMIT_BPS.contains(&bps))
        {
            return Err(AppError::invalid_input("bytesPerSec"));
        }
        let bps = req.bytes_per_sec;
        let gates = &self.rate_gates;
        self.edit_channel(|reg| {
            let channel = reg.set_limit(&req.id, bps)?;
            gates.set_channel(req.id.clone(), bps);
            Some(channel)
        })
        .await
    }

    /// The gates this engine's byte paths wait on.
    pub(crate) fn rate_gates(&self) -> RateGates {
        self.rate_gates.clone()
    }
}
