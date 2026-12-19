//! Per-channel stream count (AIMD): +1 after sustained success, halved on HTTP 429/503.

pub const MIN_STREAMS: u8 = 1;
pub const MAX_STREAMS: u8 = 8;
/// Streams a channel starts a download with.
pub const START_STREAMS: u8 = 4;
/// Ranges completed in a row, without a throttle, before one more stream is allowed.
pub const GROW_AFTER_OK: u32 = 4;

const TOO_MANY_REQUESTS: u16 = 429;
const SERVICE_UNAVAILABLE: u16 = 503;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCtl {
    target: u8,
    ok_streak: u32,
}

impl Default for StreamCtl {
    fn default() -> Self {
        Self {
            target: START_STREAMS,
            ok_streak: 0,
        }
    }
}

impl StreamCtl {
    pub fn new() -> Self {
        Self::default()
    }

    /// A range on this channel completed.
    pub fn on_ok(&mut self) {
        self.ok_streak += 1;
        if self.ok_streak >= GROW_AFTER_OK {
            self.ok_streak = 0;
            self.target = (self.target + 1).min(MAX_STREAMS);
        }
    }

    /// The server answered `status`; only 429 and 503 mean "fewer connections", others are ignored.
    pub fn on_throttled(&mut self, status: u16) {
        if status != TOO_MANY_REQUESTS && status != SERVICE_UNAVAILABLE {
            return;
        }
        self.ok_streak = 0;
        self.target = (self.target / 2).max(MIN_STREAMS);
    }

    /// Streams this channel should run now (1..=8).
    pub fn target(&self) -> u8 {
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grown_to_max() -> StreamCtl {
        let mut ctl = StreamCtl::new();
        for _ in 0..100 {
            ctl.on_ok();
        }
        ctl
    }

    #[test]
    fn grows_by_one_after_streak_up_to_eight() {
        let mut ctl = StreamCtl::new();
        assert_eq!(ctl.target(), START_STREAMS);
        for _ in 1..GROW_AFTER_OK {
            ctl.on_ok();
        }
        assert_eq!(ctl.target(), START_STREAMS);
        ctl.on_ok();
        assert_eq!(ctl.target(), START_STREAMS + 1);
        assert_eq!(grown_to_max().target(), MAX_STREAMS);
    }

    #[test]
    fn halves_on_429_and_503_down_to_one() {
        let mut ctl = grown_to_max();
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
        let mut ctl = grown_to_max();
        for status in [200, 404, 500, 502] {
            ctl.on_throttled(status);
        }
        assert_eq!(ctl.target(), MAX_STREAMS);
        let mut ctl = StreamCtl::new();
        for _ in 1..GROW_AFTER_OK {
            ctl.on_ok();
        }
        ctl.on_throttled(503);
        ctl.on_ok();
        assert_eq!(ctl.target(), START_STREAMS / 2);
    }
}
