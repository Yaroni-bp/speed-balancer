//! Month buckets for usage history (`YYYY-MM`) and month math; day text lives in `crate::schedule`.

use crate::schedule::LocalDate;

const MONTHS: i64 = 12;

/// Months since year 0 (January = 0), so a month range is plain integer math.
pub(super) fn month_index(d: LocalDate) -> i64 {
    i64::from(d.year) * MONTHS + i64::from(d.month) - 1
}

/// `YYYY-MM` of a `month_index`.
pub(super) fn format_month(index: i64) -> String {
    format!(
        "{:04}-{:02}",
        index.div_euclid(MONTHS),
        index.rem_euclid(MONTHS) + 1
    )
}
