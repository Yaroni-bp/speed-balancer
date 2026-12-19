use super::*;
use crate::api::{ErrorCode, ParamValue};

fn d(year: i32, month: u8, day: u8) -> LocalDate {
    LocalDate { year, month, day }
}

const CAP: u64 = 100_000_000;

#[test]
fn reset_day_31_clamps_to_the_last_day_of_short_months() {
    assert_eq!(period_start(31, d(2026, 2, 28)), d(2026, 2, 28));
    assert_eq!(period_start(31, d(2026, 2, 27)), d(2026, 1, 31));
    assert_eq!(period_start(31, d(2028, 2, 29)), d(2028, 2, 29));
    assert_eq!(period_start(31, d(2026, 4, 30)), d(2026, 4, 30));
    assert_eq!(period_start(31, d(2026, 5, 1)), d(2026, 4, 30));
    assert_eq!(next_reset(31, d(2026, 2, 1)), d(2026, 2, 28));
    assert_eq!(next_reset(31, d(2026, 3, 31)), d(2026, 4, 30));
}

#[test]
fn year_boundaries_never_panic() {
    assert_eq!(period_start(5, d(2027, 1, 4)), d(2026, 12, 5));
    assert_eq!(next_reset(5, d(2026, 12, 5)), d(2027, 1, 5));
    assert_eq!(next_reset(1, d(2026, 12, 31)), d(2027, 1, 1));
    assert_eq!(period_start(29, d(2027, 3, 1)), d(2027, 2, 28));
    // Out-of-range days are clamped, never a panic.
    assert_eq!(period_start(0, d(2026, 3, 1)), d(2026, 3, 1));
    let _ = next_reset(200, d(i32::MAX, 12, 31));
    let _ = period_start(200, d(i32::MIN, 1, 1));
}

#[test]
fn passing_the_reset_day_zeroes_usage_and_re_arms_the_warning() {
    let mut c = Counter::new(5, d(2026, 3, 10));
    c.add(CAP);
    assert!(c.take_warning(CAP));
    assert!(!c.roll(5, d(2026, 4, 4)));
    assert_eq!(c.used, CAP);
    assert!(c.roll(5, d(2026, 4, 5)));
    assert_eq!(c.used, 0);
    assert_eq!(c.warned_period, None);
    assert_eq!(c.period_start, d(2026, 4, 5));
}

#[test]
fn clock_moved_back_across_a_reset_does_not_reset_twice() {
    let mut c = Counter::new(5, d(2026, 4, 6));
    c.add(42);
    assert!(!c.roll(5, d(2026, 4, 4)), "back before the reset");
    assert_eq!(c.period_start, d(2026, 4, 5));
    assert!(!c.roll(5, d(2026, 4, 6)), "forward again: same period");
    assert_eq!(c.used, 42);
}

#[test]
fn future_stored_period_start_causes_no_reset_and_reset_now_works() {
    let mut c = Counter::new(5, d(2027, 3, 6));
    c.add(7);
    assert!(!c.roll(5, d(2026, 12, 6)));
    assert_eq!(c.used, 7);
    c.reset(period_start(5, d(2026, 12, 6)));
    assert_eq!(c.used, 0);
    assert_eq!(c.period_start, d(2026, 12, 5));
}

#[test]
fn raising_the_cap_above_usage_clears_reached_at_once() {
    let mut c = Counter::new(1, d(2026, 1, 1));
    c.add(CAP);
    assert_eq!(c.level(CAP), Level::Reached);
    assert_eq!(c.level(CAP * 2), Level::Below);
}

#[test]
fn ninety_percent_fires_exactly_once_per_period() {
    let mut c = Counter::new(1, d(2026, 1, 1));
    c.add(CAP / 10 * 9 - 1);
    assert!(!c.take_warning(CAP));
    c.add(1);
    assert!(c.take_warning(CAP));
    assert!(!c.take_warning(CAP));
    c.add(CAP);
    assert!(
        !c.take_warning(CAP),
        "reached in the same period: no second toast"
    );
    assert!(c.roll(1, d(2026, 2, 1)));
    c.add(CAP);
    assert!(c.take_warning(CAP));
}

#[test]
fn thresholds_are_exact_integers_at_the_largest_cap() {
    let cap = *CAP_BYTES.end();
    let warn = cap / 10 * 9;
    assert_eq!(level(warn - 1, cap), Level::Below);
    assert_eq!(level(warn, cap), Level::Warn);
    assert_eq!(level(warn + 1, cap), Level::Warn);
    assert_eq!(level(cap - 1, cap), Level::Warn);
    assert_eq!(level(cap, cap), Level::Reached);
    assert_eq!(level(u64::MAX, u64::MAX), Level::Reached);
    assert_eq!(level(u64::MAX - 1, u64::MAX), Level::Warn);
}

#[test]
fn sums_saturate_instead_of_wrapping() {
    let mut c = Counter::new(1, d(2026, 1, 1));
    c.add(u64::MAX);
    c.add(u64::MAX);
    assert_eq!(c.used, u64::MAX);
    assert_eq!(c.level(*CAP_BYTES.end()), Level::Reached);
    assert!(MAX_UI_BYTES < u64::MAX && c.used.min(MAX_UI_BYTES) == MAX_UI_BYTES);
}

#[test]
fn setting_bounds_name_the_field() {
    let ok = DataCapSetting {
        cap_bytes: *CAP_BYTES.start(),
        reset_day: 31,
    };
    assert!(validate_setting(&ok).is_ok());
    let field = |cap_bytes, reset_day| {
        let err = validate_setting(&DataCapSetting {
            cap_bytes,
            reset_day,
        })
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
        err.params.and_then(|p| p.get("field").cloned())
    };
    assert_eq!(field(9_999_999, 1), Some(ParamValue::from("capBytes")));
    assert_eq!(
        field(100_000_000_000_001, 1),
        Some(ParamValue::from("capBytes"))
    );
    assert_eq!(field(CAP, 0), Some(ParamValue::from("resetDay")));
    assert_eq!(field(CAP, 32), Some(ParamValue::from("resetDay")));
}
