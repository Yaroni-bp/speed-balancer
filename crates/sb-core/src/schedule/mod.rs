//! Scheduler (L02, ARCHITECTURE §15.6): local wall-clock types and calendar math shared by every
//! `LocalClock` (winnet, src-tauri fallback, testkit), the DST walker, and the window math.

mod date;
mod dst;
mod window;

#[cfg(test)]
mod tests;

use std::time::{SystemTime, UNIX_EPOCH};

pub use date::{format_date, parse_date};
pub use dst::resolve_local;
pub use window::{current_stop, is_open, next_start, status, validate};

use crate::api::Weekday;

pub const MS_PER_MINUTE: i64 = 60_000;
pub const MINUTES_PER_DAY: i64 = 1_440;
/// Days from 0000-03-01 to 1970-01-01 in the proleptic Gregorian calendar (civil-days algorithm).
const UNIX_EPOCH_DAYS: i64 = 719_468;
const DAYS_PER_ERA: i64 = 146_097;
const YEARS_PER_ERA: i64 = 400;
/// 1970-01-01 was a Thursday (Monday = 0).
const EPOCH_WEEKDAY: i64 = 3;

/// A calendar date in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDate {
    pub year: i32,
    /// 1..=12
    pub month: u8,
    /// 1..=31
    pub day: u8,
}

/// Local wall-clock time at minute precision, as the user's taskbar clock shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDateTime {
    pub date: LocalDate,
    /// 0 = Monday … 6 = Sunday (the contract's `Weekday`).
    pub weekday: Weekday,
    /// Minute of day 0..=1439.
    pub minute: u16,
}

impl LocalDate {
    /// Days since 1970-01-01 (negative before).
    pub fn to_days(self) -> i64 {
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(YEARS_PER_ERA);
        let yoe = year - era * YEARS_PER_ERA;
        let shifted_month = (month + 9) % 12;
        let doy = (153 * shifted_month + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * DAYS_PER_ERA + doe - UNIX_EPOCH_DAYS
    }

    /// The date `days` after 1970-01-01.
    pub fn from_days(days: i64) -> Self {
        let z = days + UNIX_EPOCH_DAYS;
        let era = z.div_euclid(DAYS_PER_ERA);
        let doe = z - era * DAYS_PER_ERA;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * YEARS_PER_ERA + i64::from(month <= 2);
        // Bounded by construction: month 1..=12, day 1..=31; years fit i32 for any epoch-ms input.
        Self {
            year: year as i32,
            month: month as u8,
            day: day as u8,
        }
    }

    /// 0 = Monday … 6 = Sunday.
    pub fn weekday(self) -> Weekday {
        (self.to_days() + EPOCH_WEEKDAY).rem_euclid(7) as Weekday
    }
}

impl LocalDateTime {
    /// `minute` (0..=1439) on `date`.
    pub fn on(date: LocalDate, minute: u16) -> Self {
        Self {
            date,
            weekday: date.weekday(),
            minute,
        }
    }

    /// From minutes since 1970-01-01 00:00 on a zone-less calendar.
    pub fn from_minutes(total: i64) -> Self {
        let date = LocalDate::from_days(total.div_euclid(MINUTES_PER_DAY));
        // rem_euclid keeps the minute in 0..1440, which fits u16.
        Self::on(date, total.rem_euclid(MINUTES_PER_DAY) as u16)
    }

    /// Minutes since 1970-01-01 00:00 on a zone-less calendar.
    pub fn to_minutes(self) -> i64 {
        self.date.to_days() * MINUTES_PER_DAY + i64::from(self.minute)
    }

    pub fn plus_minutes(self, minutes: i64) -> Self {
        Self::from_minutes(self.to_minutes() + minutes)
    }

    /// The UTC wall clock at `epoch_ms` (seconds dropped).
    pub fn utc(epoch_ms: i64) -> Self {
        Self::from_minutes(epoch_ms.div_euclid(MS_PER_MINUTE))
    }

    /// Epoch ms when this minute is read as UTC (fallback when no time zone is known).
    pub fn as_utc_ms(self) -> i64 {
        self.to_minutes() * MS_PER_MINUTE
    }
}

/// Current Unix time in ms (0 before the epoch, saturating far in the future).
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
