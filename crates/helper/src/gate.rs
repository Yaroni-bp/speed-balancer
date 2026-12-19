//! Per-channel relay state (protocol 2): the `limitBps` gate on the remote -> TUN copy (governor GCRA over
//! 16 KiB cells, burst ≈ 250 ms), `channelBytes` counters and the `closeFlows` signal. Flows hold a `Lane`.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use sb_core::ipc::ChannelBytes;
use tokio::sync::watch;

/// Gate cell (ARCHITECTURE §16.1, same rule as the app's gates).
pub const CELL: usize = 16 * 1024;
const CELL_BYTES: u64 = CELL as u64;
/// Burst = a quarter of the per-second rate (≈ 250 ms).
const BURST_DIVISOR: u32 = 4;

type Limiter = Arc<DefaultDirectRateLimiter>;
/// A flow's view of its lane's `closeFlows` epoch.
pub type CloseSignal = watch::Receiver<u64>;

/// Quota for a validated `limitBps` (cells/s rounded to nearest, at least one; burst at least one cell).
/// 100 000 B/s → 6 cells/s, 10^10 B/s → 610 352 cells/s. `None` only for a value outside u32 cells.
fn quota(bps: u64) -> Option<Quota> {
    let cells = bps.checked_add(CELL_BYTES / 2)? / CELL_BYTES;
    let cells = u32::try_from(cells).ok()?.max(1);
    let burst = NonZeroU32::new((cells / BURST_DIVISOR).max(1))?;
    Some(Quota::per_second(NonZeroU32::new(cells)?).allow_burst(burst))
}

#[derive(Default)]
struct GateSlot {
    bps: Option<u64>,
    limiter: Option<Limiter>,
}

/// One channel (LUID) of the running session, shared by its flows.
pub struct Lane {
    luid: u64,
    rx: AtomicU64,
    tx: AtomicU64,
    gate: RwLock<GateSlot>,
    /// Bumped on each `closeFlows` edge; every flow of the lane subscribes at its start.
    close: watch::Sender<u64>,
}

impl Lane {
    pub fn new(luid: u64) -> Arc<Self> {
        Arc::new(Self {
            luid,
            rx: AtomicU64::new(0),
            tx: AtomicU64::new(0),
            gate: RwLock::default(),
            close: watch::Sender::new(0),
        })
    }

    pub fn luid(&self) -> u64 {
        self.luid
    }

    /// Swaps the gate only when the limit changed; open flows pick up the new one at their next cell.
    pub fn set_limit(&self, bps: Option<u64>) {
        let mut slot = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        if slot.bps == bps {
            return;
        }
        let limiter = bps
            .and_then(quota)
            .map(|q| Arc::new(RateLimiter::direct(q)));
        if bps.is_some() && limiter.is_none() {
            tracing::warn!(
                luid = self.luid,
                "channel limit out of gate range; not gated"
            );
        }
        *slot = GateSlot { bps, limiter };
    }

    fn limiter(&self) -> Option<Limiter> {
        let slot = self.gate.read().unwrap_or_else(PoisonError::into_inner);
        slot.limiter.clone()
    }

    /// The channel came back after removal: its counters start again at 0 (contract).
    pub fn zero(&self) {
        self.rx.store(0, Ordering::Relaxed);
        self.tx.store(0, Ordering::Relaxed);
    }

    pub fn bytes(&self) -> ChannelBytes {
        ChannelBytes {
            luid: self.luid,
            rx: self.rx.load(Ordering::Relaxed),
            tx: self.tx.load(Ordering::Relaxed),
        }
    }

    pub fn add_tx(&self, n: usize) {
        saturating_add(&self.tx, n);
    }

    /// Ends every flow open on the lane; returns how many there were.
    pub fn close_flows(&self) -> usize {
        let open = self.close.receiver_count();
        self.close
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
        open
    }

    pub fn subscribe(&self) -> CloseSignal {
        self.close.subscribe()
    }
}

fn saturating_add(counter: &AtomicU64, n: usize) {
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    counter.update(Ordering::Relaxed, Ordering::Relaxed, |v| {
        v.saturating_add(n)
    });
}

/// Resolves when the lane's flows are told to close.
pub async fn closed(signal: &mut CloseSignal) {
    // The sender lives in the lane the flow holds, so `changed` never fails while it waits.
    if signal.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Remote -> TUN side of one flow: pays the channel gate one cell ahead and counts `rx`.
pub struct Meter {
    lane: Arc<Lane>,
    credit: usize,
}

impl Meter {
    pub fn new(lane: Arc<Lane>) -> Self {
        Self { lane, credit: 0 }
    }

    /// Bytes the next read may take; waits for a cell when the prepaid one is used up. Only this flow
    /// waits: the packet loop, other flows, the pipe and `pong` never touch the gate.
    pub async fn allowance(&mut self) -> usize {
        let Some(limiter) = self.lane.limiter() else {
            return usize::MAX;
        };
        if self.credit == 0 {
            limiter.until_ready().await;
            self.credit = CELL;
        }
        self.credit
    }

    /// `n` bytes went into the TUN.
    pub fn received(&mut self, n: usize) {
        self.credit = self.credit.saturating_sub(n);
        saturating_add(&self.lane.rx, n);
    }

    pub fn lane(&self) -> &Lane {
        &self.lane
    }
}
