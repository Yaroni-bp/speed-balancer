//! Data caps (L04, ARCHITECTURE §16.3): setting bounds, period dates from the reset day and the
//! integer-only counter (90 % warn, 100 % reached). Money math: saturating `u64`, `u128` compares.

#[cfg(test)]
mod tests;

use std::ops::RangeInclusive;

use crate::api::{AppError, DataCapSetting};
use crate::schedule::LocalDate;

/// 10 MB..=100 000 GB (MB = 10^6 B, GB = 10^9 B).
pub const CAP_BYTES: RangeInclusive<u64> = 10_000_000..=100_000_000_000_000;
pub const RESET_DAY: RangeInclusive<u8> = 1..=31;
/// Largest integer the UI's JS number holds exactly (2^53 − 1).
pub const MAX_UI_BYTES: u64 = (1 << 53) - 1;
const MONTHS: u8 = 12;
/// Warn at `WARN_NUM / WARN_DEN` of the cap (90 %).
const WARN_NUM: u128 = 9;
const WARN_DEN: u128 = 10;

/// Errors name the failing request field (`capBytes` / `resetDay`).
pub fn validate_setting(cap: &DataCapSetting) -> Result<(), AppError> {
    if !CAP_BYTES.contains(&cap.cap_bytes) {
        return Err(AppError::invalid_input("capBytes"));
    }
    if !RESET_DAY.contains(&cap.reset_day) {
        return Err(AppError::invalid_input("resetDay"));
    }
    Ok(())
}

/// Where usage stands against the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Below,
    /// ≥ 90 %.
    Warn,
    /// ≥ 100 %.
    Reached,
}

/// Integer thresholds only (`u128`, so no product overflows).
pub fn level(used: u64, cap: u64) -> Level {
    if used >= cap {
        Level::Reached
    } else if u128::from(used) * WARN_DEN >= u128::from(cap) * WARN_NUM {
        Level::Warn
    } else {
        Level::Below
    }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The period start day in that month: the reset day, or the month's last day when shorter.
fn start_in(year: i32, month: u8, reset_day: u8) -> LocalDate {
    LocalDate {
        year,
        month,
        day: reset_day.clamp(1, days_in_month(year, month)),
    }
}

fn prev_month(year: i32, month: u8) -> (i32, u8) {
    if month <= 1 {
        (year.saturating_sub(1), MONTHS)
    } else {
        (year, month - 1)
    }
}

fn next_month(year: i32, month: u8) -> (i32, u8) {
    if month >= MONTHS {
        (year.saturating_add(1), 1)
    } else {
        (year, month + 1)
    }
}

/// The latest date ≤ `today` whose day is `min(reset_day, days in that month)`.
pub fn period_start(reset_day: u8, today: LocalDate) -> LocalDate {
    let this = start_in(today.year, today.month, reset_day);
    if today >= this {
        return this;
    }
    let (year, month) = prev_month(today.year, today.month);
    start_in(year, month, reset_day)
}

/// The first period start after `today` (local midnight of the next reset).
pub fn next_reset(reset_day: u8, today: LocalDate) -> LocalDate {
    let this = start_in(today.year, today.month, reset_day);
    if today < this {
        return this;
    }
    let (year, month) = next_month(today.year, today.month);
    start_in(year, month, reset_day)
}

/// One channel's usage in its current period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counter {
    pub used: u64,
    pub period_start: LocalDate,
    /// Period start of the period whose 90 % toast was shown.
    pub warned_period: Option<LocalDate>,
}

impl Counter {
    /// Counting starts at 0 in the period `today` falls in.
    pub fn new(reset_day: u8, today: LocalDate) -> Self {
        Self {
            used: 0,
            period_start: period_start(reset_day, today),
            warned_period: None,
        }
    }

    pub fn add(&mut self, bytes: u64) {
        self.used = self.used.saturating_add(bytes);
    }

    /// "Reset now" / a new period: usage 0 and the 90 % toast re-armed.
    pub fn reset(&mut self, period_start: LocalDate) {
        self.used = 0;
        self.period_start = period_start;
        self.warned_period = None;
    }

    pub fn level(&self, cap: u64) -> Level {
        level(self.used, cap)
    }

    /// Starts a new period when `today` is in a later one; the stored start never moves back, so
    /// a clock set back (or a stored start in the future) never resets twice. `true` on a reset.
    pub fn roll(&mut self, reset_day: u8, today: LocalDate) -> bool {
        let start = period_start(reset_day, today);
        if start <= self.period_start {
            return false;
        }
        self.reset(start);
        true
    }

    /// `true` once per period, the first time usage is at ≥ 90 %.
    pub fn take_warning(&mut self, cap: u64) -> bool {
        if self.level(cap) == Level::Below || self.warned_period == Some(self.period_start) {
            return false;
        }
        self.warned_period = Some(self.period_start);
        true
    }
}
