//! Window math (FR-043/044). A window belongs to the day it starts on; one with stop < start runs
//! into the next day even when that day is not selected.

use super::{LocalDate, LocalDateTime, MINUTES_PER_DAY};
use crate::api::{AppError, Schedule, ScheduleStatus, Weekday};

const FIELD: &str = "schedule";
const LAST_WEEKDAY: Weekday = 6;
const DAYS_PER_WEEK: usize = 7;
/// A week plus today covers every selected weekday.
const SEARCH_DAYS: i64 = 7;

/// Days 1..7 unique entries 0..=6, minutes 0..=1439, start ≠ stop (`invalid_input`, field `schedule`).
pub fn validate(schedule: &Schedule) -> Result<(), AppError> {
    let days = &schedule.days;
    let mut seen = [false; DAYS_PER_WEEK];
    let unique_days = days.iter().all(|&d| {
        let fresh = d <= LAST_WEEKDAY && !seen[usize::from(d)];
        if fresh {
            seen[usize::from(d)] = true;
        }
        fresh
    });
    let in_day = |m: u16| i64::from(m) < MINUTES_PER_DAY;
    let ok = !days.is_empty()
        && unique_days
        && in_day(schedule.start_min)
        && in_day(schedule.stop_min)
        && schedule.start_min != schedule.stop_min;
    if ok {
        Ok(())
    } else {
        Err(AppError::invalid_input(FIELD))
    }
}

fn crosses_midnight(schedule: &Schedule) -> bool {
    schedule.stop_min < schedule.start_min
}

fn selected(schedule: &Schedule, weekday: Weekday) -> bool {
    schedule.days.contains(&weekday)
}

fn day_after(date: LocalDate, days: i64) -> LocalDate {
    LocalDate::from_days(date.to_days() + days)
}

/// End of the window `now` is in; `None` when closed or the schedule is off.
pub fn current_stop(schedule: &Schedule, now: LocalDateTime) -> Option<LocalDateTime> {
    if !schedule.enabled {
        return None;
    }
    let crosses = crosses_midnight(schedule);
    let minute = now.minute;
    let started_today = selected(schedule, now.weekday)
        && minute >= schedule.start_min
        && (crosses || minute < schedule.stop_min);
    if started_today {
        let stop_day = if crosses {
            day_after(now.date, 1)
        } else {
            now.date
        };
        return Some(LocalDateTime::on(stop_day, schedule.stop_min));
    }
    let yesterday = (now.weekday + LAST_WEEKDAY) % 7;
    let from_yesterday = crosses && minute < schedule.stop_min && selected(schedule, yesterday);
    from_yesterday.then(|| LocalDateTime::on(now.date, schedule.stop_min))
}

/// True when the schedule is off or `now` is inside a window.
pub fn is_open(schedule: &Schedule, now: LocalDateTime) -> bool {
    !schedule.enabled || current_stop(schedule, now).is_some()
}

/// The first window start strictly after `now`; `None` when the schedule is off.
pub fn next_start(schedule: &Schedule, now: LocalDateTime) -> Option<LocalDateTime> {
    if !schedule.enabled {
        return None;
    }
    (0..=SEARCH_DAYS)
        .map(|d| (d, day_after(now.date, d)))
        .find(|&(d, date)| {
            selected(schedule, date.weekday()) && (d > 0 || schedule.start_min > now.minute)
        })
        .map(|(_, date)| LocalDateTime::on(date, schedule.start_min))
}

/// The contract's `ScheduleStatus`; `to_epoch_ms` is the clock's DST-aware conversion.
pub fn status(
    schedule: &Schedule,
    now: LocalDateTime,
    to_epoch_ms: impl Fn(LocalDateTime) -> i64,
) -> ScheduleStatus {
    ScheduleStatus {
        open: is_open(schedule, now),
        next_start_at: next_start(schedule, now).map(&to_epoch_ms),
        next_stop_at: current_stop(schedule, now).map(&to_epoch_ms),
    }
}
