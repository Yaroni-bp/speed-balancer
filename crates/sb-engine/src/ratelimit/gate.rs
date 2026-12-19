//! One GCRA gate over 16 KiB cells (ARCHITECTURE §16.1). Callers pay for bytes already read, so the
//! next socket read simply happens later and TCP slows the sender; nothing is buffered here.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};

/// Bytes per governor cell.
pub(crate) const CELL: u64 = 16 * 1024;
/// Burst ≈ this fraction of one second of the rate (250 ms).
const BURST_DIVISOR: u64 = 4;
const NANOS_PER_SEC: u64 = 1_000_000_000;

pub(crate) struct Gate {
    bps: u64,
    limiter: DefaultDirectRateLimiter,
    burst: NonZeroU32,
    /// Bytes paid by all callers together; a caller owes the cell boundaries its bytes cross, so small
    /// reads (SOCKS ≈ 1.4 KB) are charged exactly on average instead of a whole cell each.
    paid: AtomicU64,
}

impl Gate {
    /// `None` only for a zero rate (callers pass validated `LIMIT_BPS` values).
    pub(crate) fn new(bps: u64) -> Option<Self> {
        let period = Duration::from_nanos(CELL.saturating_mul(NANOS_PER_SEC) / bps.max(1));
        let burst_cells = (bps / BURST_DIVISOR / CELL).clamp(1, u64::from(u32::MAX));
        let burst = NonZeroU32::new(u32::try_from(burst_cells).ok()?)?;
        let quota = Quota::with_period(period)?.allow_burst(burst);
        Some(Self {
            bps,
            limiter: RateLimiter::direct(quota),
            burst,
            paid: AtomicU64::new(0),
        })
    }

    pub(crate) fn bps(&self) -> u64 {
        self.bps
    }

    /// Whole cells `bytes` adds to the running total (see `paid`).
    pub(crate) fn owe(&self, bytes: u64) -> u64 {
        let before = self.paid.fetch_add(bytes, Ordering::Relaxed);
        (before.wrapping_add(bytes) / CELL).saturating_sub(before / CELL)
    }

    /// Takes at most one burst; returns the cells still owed. Chunking keeps `until_n_ready` below
    /// `InsufficientCapacity` and lets the caller pick up a swapped gate between chunks.
    pub(crate) async fn take_chunk(&self, owed: u64) -> u64 {
        let chunk = owed.min(u64::from(self.burst.get()));
        let Some(n) = u32::try_from(chunk).ok().and_then(NonZeroU32::new) else {
            return 0;
        };
        // n ≤ burst, so capacity is always sufficient.
        let _ = self.limiter.until_n_ready(n).await;
        owed - chunk
    }
}
