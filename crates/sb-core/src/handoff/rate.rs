//! Sliding-window limit on accepted handoffs (FR-049: at most 10 in any 60 s), enforced in the app (D24).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RateWindow {
    max: usize,
    window: Duration,
    admitted: VecDeque<Instant>,
}

impl RateWindow {
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            admitted: VecDeque::with_capacity(max),
        }
    }

    /// True (and counted) when fewer than `max` were admitted in the `window` before `now`.
    pub fn admit(&mut self, now: Instant) -> bool {
        while let Some(&oldest) = self.admitted.front() {
            if now.saturating_duration_since(oldest) < self.window {
                break;
            }
            self.admitted.pop_front();
        }
        if self.admitted.len() >= self.max {
            return false;
        }
        self.admitted.push_back(now);
        true
    }
}
