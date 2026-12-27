//! Per-channel stream count (AIMD) under a user-set limit: +1 after sustained success, halved on
//! HTTP 429/503.
//! `speed` measures the connections, `slow` picks one to replace, `tune` looks for a useful count.

pub mod slow;
pub mod speed;
pub mod tune;

pub const MIN_STREAMS: u8 = 1;
/// Ranges completed in a row, without a throttle, before one more stream is allowed.
pub const GROW_AFTER_OK: u32 = 4;

const TOO_MANY_REQUESTS: u16 = 429;
const SERVICE_UNAVAILABLE: u16 = 503;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCtl {
    target: u8,
    limit: u8,
    ok_streak: u32,
    /// The count `tune` allows; `None` = auto-tune is off.
    tuned: Option<u8>,
}

impl StreamCtl {
    /// Starts at `limit` streams (`connectionsPerChannel`).
    pub fn new(limit: u8) -> Self {
        let limit = limit.max(MIN_STREAMS);
        Self {
            target: limit,
            limit,
            ok_streak: 0,
            tuned: None,
        }
    }

    /// Starts at a few streams; a `Tuner` raises the count while that makes the channel faster.
    pub fn auto_tuned(limit: u8) -> Self {
        let mut ctl = Self::new(limit);
        ctl.set_tuned(tune::START_STREAMS);
        ctl
    }

    fn set_tuned(&mut self, count: u8) {
        self.tuned = Some(count.min(self.limit));
    }

    /// A channel running at the old limit follows the new one; a throttled one only gets capped.
    pub fn set_limit(&mut self, limit: u8) {
        let limit = limit.max(MIN_STREAMS);
        let at_limit = self.target == self.limit;
        self.limit = limit;
        self.target = if at_limit {
            limit
        } else {
            self.target.min(limit)
        };
        self.tuned = self.tuned.map(|count| count.min(limit));
    }

    /// A range on this channel completed.
    pub fn on_ok(&mut self) {
        self.ok_streak += 1;
        if self.ok_streak >= GROW_AFTER_OK {
            self.ok_streak = 0;
            self.target = self.target.saturating_add(1).min(self.limit);
        }
    }

    /// The server answered `status`; only 429 and 503 mean "fewer connections", others are ignored.
    pub fn on_throttled(&mut self, status: u16) {
        if status != TOO_MANY_REQUESTS && status != SERVICE_UNAVAILABLE {
            return;
        }
        self.ok_streak = 0;
        self.target = (self.target() / 2).max(MIN_STREAMS);
        self.tuned = self.tuned.map(|_| self.target);
    }

    /// Streams this channel should run now (1..=limit).
    pub fn target(&self) -> u8 {
        self.tuned
            .map_or(self.target, |count| count.min(self.target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u8 = 8;

    fn complete_ranges(ctl: &mut StreamCtl, count: u32) {
        for _ in 0..count {
            ctl.on_ok();
        }
    }

    #[test]
    fn grows_by_one_after_streak_up_to_the_limit() {
        let mut ctl = StreamCtl::new(LIMIT);
        assert_eq!(ctl.target(), LIMIT);
        ctl.on_throttled(429);
        let reduced = ctl.target();
        assert_eq!(reduced, LIMIT / 2);
        complete_ranges(&mut ctl, GROW_AFTER_OK - 1);
        assert_eq!(ctl.target(), reduced);
        ctl.on_ok();
        assert_eq!(ctl.target(), reduced + 1);
        complete_ranges(&mut ctl, 100);
        assert_eq!(ctl.target(), LIMIT);
    }

    #[test]
    fn halves_on_429_and_503_down_to_one() {
        let mut ctl = StreamCtl::new(LIMIT);
        ctl.on_throttled(429);
        assert_eq!(ctl.target(), 4);
        ctl.on_throttled(503);
        assert_eq!(ctl.target(), 2);
        ctl.on_throttled(429);
        ctl.on_throttled(429);
        assert_eq!(ctl.target(), MIN_STREAMS);
    }

    #[test]
    fn other_statuses_are_ignored_and_throttle_resets_streak() {
        let mut ctl = StreamCtl::new(LIMIT);
        for status in [200, 404, 500, 502] {
            ctl.on_throttled(status);
        }
        assert_eq!(ctl.target(), LIMIT);
        complete_ranges(&mut ctl, GROW_AFTER_OK - 1);
        ctl.on_throttled(503);
        ctl.on_ok();
        assert_eq!(ctl.target(), LIMIT / 2);
    }

    #[test]
    fn a_channel_at_its_limit_follows_it_down_and_up() {
        let mut ctl = StreamCtl::new(LIMIT);
        ctl.set_limit(3);
        assert_eq!(ctl.target(), 3);
        complete_ranges(&mut ctl, 100);
        assert_eq!(ctl.target(), 3);
        ctl.set_limit(16);
        assert_eq!(ctl.target(), 16);
    }

    #[test]
    fn a_throttled_channel_keeps_its_target_and_grows_to_the_new_limit() {
        let mut ctl = StreamCtl::new(LIMIT);
        ctl.on_throttled(429);
        ctl.set_limit(6);
        assert_eq!(ctl.target(), 4);
        ctl.set_limit(10);
        assert_eq!(ctl.target(), 4);
        complete_ranges(&mut ctl, 100);
        assert_eq!(ctl.target(), 10);
        ctl.on_throttled(503);
        ctl.set_limit(2);
        assert_eq!(ctl.target(), 2);
    }
}
