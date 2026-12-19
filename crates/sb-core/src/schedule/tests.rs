use std::convert::Infallible;

use super::*;
use crate::api::{AppError, Schedule};

/// 2026-12-07 is a Monday; days 7..13 run Monday..Sunday.
fn at(day: u8, hour: u16, minute: u16) -> LocalDateTime {
    let date = LocalDate {
        year: 2026,
        month: 12,
        day,
    };
    LocalDateTime::on(date, hour * 60 + minute)
}

fn sched(days: &[u8], start: (u16, u16), stop: (u16, u16)) -> Schedule {
    Schedule {
        enabled: true,
        days: days.to_vec(),
        start_min: start.0 * 60 + start.1,
        stop_min: stop.0 * 60 + stop.1,
    }
}

#[test]
fn civil_days_round_trip_and_weekdays() {
    // (year, month, day), days since epoch, weekday (Monday = 0)
    let cases = [
        ((1970, 1, 1), 0, 3),
        ((2000, 2, 29), 11_016, 1),
        ((2026, 12, 5), 20_792, 5),
        ((2026, 12, 7), 20_794, 0),
    ];
    for ((year, month, day), days, weekday) in cases {
        let date = LocalDate { year, month, day };
        assert_eq!(date.to_days(), days);
        assert_eq!(LocalDate::from_days(days), date);
        assert_eq!(date.weekday(), weekday);
    }
    let late = at(31, 23, 59).plus_minutes(1);
    assert_eq!((late.date.year, late.date.month, late.minute), (2027, 1, 0));
    assert_eq!(LocalDateTime::utc(late.as_utc_ms() + 59_999), late);
}

#[test]
fn date_text_round_trips() {
    for text in ["2024-01-01", "2028-02-29", "0001-12-31"] {
        let date = parse_date(text).unwrap();
        assert_eq!(format_date(date), text);
    }
    let first = LocalDate {
        year: 2024,
        month: 1,
        day: 1,
    };
    assert_eq!(parse_date("2024-01-01"), Some(first));
}

#[test]
fn date_text_is_strict_4_2_2_ascii_digits() {
    let rejected = [
        "+202-01-01",
        "2024-+1-01",
        "2024-01-1-",
        "2024-1-011",
        "2024-01-01-01",
        "２０２４-01-01",
        "2024-01-+1",
        " 2024-01-1",
        "2024/01/01",
        "2027-02-29",
        "2026-13-01",
        "2026-01-00",
        "",
    ];
    for bad in rejected {
        assert_eq!(parse_date(bad), None, "{bad}");
    }
}

#[test]
fn window_belongs_to_the_day_it_starts_on() {
    // Monday only, 22:00 → 02:00.
    let s = sched(&[0], (22, 0), (2, 0));
    assert!(is_open(&s, at(7, 22, 0)));
    assert!(is_open(&s, at(7, 23, 59)));
    assert!(is_open(&s, at(8, 1, 59)), "runs into unselected Tuesday");
    assert!(!is_open(&s, at(8, 2, 0)));
    assert!(!is_open(&s, at(8, 23, 0)), "no window starts on Tuesday");
    assert!(!is_open(&s, at(7, 1, 0)), "Sunday is not selected");
    assert!(!is_open(&s, at(7, 21, 59)));
    assert_eq!(current_stop(&s, at(7, 23, 0)), Some(at(8, 2, 0)));
    assert_eq!(current_stop(&s, at(8, 0, 30)), Some(at(8, 2, 0)));
    assert_eq!(current_stop(&s, at(8, 3, 0)), None);
    assert_eq!(next_start(&s, at(7, 23, 0)), Some(at(14, 22, 0)));
}

#[test]
fn sunday_window_wraps_into_monday() {
    // Sunday only, 23:00 → 01:00.
    let s = sched(&[6], (23, 0), (1, 0));
    assert!(is_open(&s, at(13, 23, 30)));
    assert!(
        is_open(&s, at(14, 0, 30)),
        "Monday 00:30 belongs to Sunday's window"
    );
    assert!(!is_open(&s, at(14, 1, 0)));
    assert!(
        !is_open(&s, at(7, 23, 30)),
        "Monday has no window of its own"
    );
    assert_eq!(current_stop(&s, at(14, 0, 30)), Some(at(14, 1, 0)));
    assert_eq!(next_start(&s, at(14, 0, 30)), Some(at(20, 23, 0)));
    // Monday only, from Sunday evening: the next start wraps the week.
    let monday = sched(&[0], (1, 0), (7, 0));
    assert_eq!(next_start(&monday, at(13, 20, 0)), Some(at(14, 1, 0)));
}

#[test]
fn single_day_window() {
    // Wednesday only, 09:00 → 17:00.
    let s = sched(&[2], (9, 0), (17, 0));
    assert!(!is_open(&s, at(9, 8, 59)));
    assert!(is_open(&s, at(9, 9, 0)));
    assert!(is_open(&s, at(9, 16, 59)));
    assert!(!is_open(&s, at(9, 17, 0)));
    assert!(!is_open(&s, at(10, 10, 0)));
    assert_eq!(next_start(&s, at(9, 8, 0)), Some(at(9, 9, 0)));
    assert_eq!(
        next_start(&s, at(9, 9, 0)),
        Some(at(16, 9, 0)),
        "strictly after now"
    );
    assert_eq!(current_stop(&s, at(9, 12, 0)), Some(at(9, 17, 0)));
}

#[test]
fn off_schedule_is_always_open() {
    let s = Schedule::default();
    assert!(!s.enabled);
    assert!(is_open(&s, at(7, 3, 0)));
    assert_eq!(next_start(&s, at(7, 3, 0)), None);
    let st = status(&s, at(7, 3, 0), LocalDateTime::as_utc_ms);
    assert_eq!(
        (st.open, st.next_start_at, st.next_stop_at),
        (true, None, None)
    );
}

#[test]
fn validate_rejects_bad_schedules() {
    let bad = AppError::invalid_input("schedule");
    assert_eq!(validate(&Schedule::default()), Ok(()));
    assert_eq!(validate(&sched(&[0], (23, 0), (1, 0))), Ok(()));
    let cases = [
        sched(&[0, 1], (6, 0), (6, 0)),
        sched(&[], (1, 0), (7, 0)),
        sched(&[0, 0], (1, 0), (7, 0)),
        sched(&[7], (1, 0), (7, 0)),
        sched(&[0], (24, 0), (7, 0)),
        sched(&[0], (1, 0), (24, 0)),
    ];
    for s in cases {
        assert_eq!(validate(&s), Err(bad.clone()), "{s:?}");
    }
    let off_but_equal = Schedule {
        enabled: false,
        ..sched(&[0], (5, 0), (5, 0))
    };
    assert_eq!(validate(&off_but_equal), Err(bad));
}

/// 2027-03-28 03:00 on the local calendar, in zone-less minutes.
fn switch_min() -> i64 {
    let date = LocalDate {
        year: 2027,
        month: 3,
        day: 28,
    };
    LocalDateTime::on(date, 180).to_minutes()
}

/// A fake zone: offset `before` until UTC minute `switch_utc`, then `after`. `utc_of` reads local
/// minutes before `local_switch` with `before`, later ones with `after` (like a naive OS answer).
struct FakeZone {
    switch_utc: i64,
    local_switch: i64,
    before: i64,
    after: i64,
}

impl FakeZone {
    /// UTC+1 → UTC+2 at 03:00 local: the wall clock jumps from 03:00 to 04:00.
    fn spring() -> Self {
        Self {
            switch_utc: switch_min() - 60,
            local_switch: switch_min(),
            before: 60,
            after: 120,
        }
    }

    /// UTC+2 → UTC+1 at 03:00 local: 02:00..02:59 happen twice; `utc_of` answers the second one.
    fn fall() -> Self {
        Self {
            switch_utc: switch_min() - 120,
            local_switch: switch_min() - 60,
            before: 120,
            after: 60,
        }
    }

    fn local_of(&self, utc_ms: i64) -> Result<LocalDateTime, Infallible> {
        let utc = utc_ms.div_euclid(MS_PER_MINUTE);
        let offset = if utc < self.switch_utc {
            self.before
        } else {
            self.after
        };
        Ok(LocalDateTime::from_minutes(utc + offset))
    }

    fn utc_of(&self, local: LocalDateTime) -> Result<i64, Infallible> {
        let m = local.to_minutes();
        let offset = if m < self.local_switch {
            self.before
        } else {
            self.after
        };
        Ok((m - offset) * MS_PER_MINUTE)
    }

    fn resolve(&self, local: LocalDateTime) -> Option<i64> {
        let Ok(found) = resolve_local(local, |l| self.utc_of(l), |u| self.local_of(u));
        found
    }
}

fn ms(minutes: i64) -> Option<i64> {
    Some(minutes * MS_PER_MINUTE)
}

#[test]
fn dst_gap_minute_maps_to_the_next_valid_minute() {
    let zone = FakeZone::spring();
    let sw = switch_min();
    // 04:00 local (UTC+2) = 02:00 UTC; every minute of the 03:xx gap lands there.
    for skipped in [sw, sw + 30, sw + 59] {
        let local = LocalDateTime::from_minutes(skipped);
        assert_eq!(zone.resolve(local), ms(sw - 60), "{local:?}");
    }
    let just_before = LocalDateTime::from_minutes(sw - 1);
    assert_eq!(zone.resolve(just_before), ms(sw - 61));
    let after = LocalDateTime::from_minutes(sw + 61);
    assert_eq!(zone.resolve(after), ms(sw - 59));
}

#[test]
fn dst_overlap_minute_maps_to_its_first_occurrence() {
    let zone = FakeZone::fall();
    let sw = switch_min();
    // 02:30 local happens at 00:30 UTC (+2) and again at 01:30 UTC (+1): the first one wins.
    let repeated = LocalDateTime::from_minutes(sw - 30);
    assert_eq!(zone.resolve(repeated), ms(sw - 150));
    let after = LocalDateTime::from_minutes(sw + 10);
    assert_eq!(zone.resolve(after), ms(sw - 50));
}

#[test]
fn status_reports_a_gap_start_as_the_next_valid_minute() {
    let zone = FakeZone::spring();
    let switch = LocalDateTime::from_minutes(switch_min());
    // Window 03:30 → 05:00 on the switch day; 03:30 does not exist that night.
    let s = Schedule {
        enabled: true,
        days: vec![switch.weekday],
        start_min: switch.minute + 30,
        stop_min: switch.minute + 120,
    };
    let to_ms = |l| zone.resolve(l).unwrap_or_default();
    let st = status(&s, switch.plus_minutes(-120), to_ms);
    assert!(!st.open);
    assert_eq!(st.next_start_at, ms(switch_min() - 60));
    assert_eq!(st.next_stop_at, None);
    let inside = status(&s, switch.plus_minutes(90), to_ms);
    assert!(inside.open);
    assert_eq!(inside.next_stop_at, ms(switch_min()));
}
