//! Token bucket for ICMPv6 replies: excess replies are dropped, never queued.

use std::time::Instant;

/// Milli-tokens per token, so refills between close packets are not lost to rounding.
const MILLI: u64 = 1000;
/// Microseconds per milli-second: refill = elapsed µs × rate / this.
const MICROS_PER_MILLI: u64 = 1000;

/// Allows up to `per_sec` events per second, with a burst of the same size.
#[derive(Debug, Clone)]
pub struct TokenBucket {
    per_sec: u64,
    milli_tokens: u64,
    last: Instant,
}

impl TokenBucket {
    /// A full bucket.
    pub fn new(per_sec: u32, now: Instant) -> Self {
        let per_sec = u64::from(per_sec);
        Self {
            per_sec,
            milli_tokens: per_sec * MILLI,
            last: now,
        }
    }

    /// Takes one token if one is available at `now`.
    pub fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_micros();
        let elapsed = u64::try_from(elapsed).unwrap_or(u64::MAX);
        let refill = elapsed.saturating_mul(self.per_sec) / MICROS_PER_MILLI;
        let full = self.per_sec * MILLI;
        self.milli_tokens = self.milli_tokens.saturating_add(refill).min(full);
        self.last = self.last.max(now);
        if self.milli_tokens < MILLI {
            return false;
        }
        self.milli_tokens -= MILLI;
        true
    }
}
