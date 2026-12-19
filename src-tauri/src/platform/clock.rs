//! `LocalClock` via winnet's dynamic time-zone conversion (D19).

use sb_core::schedule::{LocalDateTime, now_ms};
use sb_engine::platform::LocalClock;

pub struct WinClock;

impl LocalClock for WinClock {
    /// Falls back to the UTC wall clock when the time-zone API fails (a wrong offset beats no schedule).
    fn now_local(&self) -> LocalDateTime {
        winnet::clock::now_local().unwrap_or_else(|e| {
            tracing::warn!(error = %e, "local clock unavailable; using UTC");
            LocalDateTime::utc(now_ms())
        })
    }

    fn to_epoch_ms(&self, local: LocalDateTime) -> i64 {
        winnet::clock::to_epoch_ms(local).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "local time conversion failed; reading it as UTC");
            local.as_utc_ms()
        })
    }
}
