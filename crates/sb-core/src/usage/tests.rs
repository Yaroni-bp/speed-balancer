use std::collections::{BTreeMap, HashMap};

use super::*;
use crate::api::StatsRange;
use crate::caps::MAX_UI_BYTES;

const A: &str = "{aaaaaaaa-0000-4000-8000-000000000001}";
const B: &str = "{bbbbbbbb-0000-4000-8000-000000000002}";
const C: &str = "{cccccccc-0000-4000-8000-000000000003}";

fn d(year: i32, month: u8, day: u8) -> LocalDate {
    LocalDate { year, month, day }
}

fn plus(date: LocalDate, days: i64) -> LocalDate {
    LocalDate::from_days(date.to_days() + days)
}

fn live(ids: &[(&str, &str, u8)]) -> Live {
    let channels = ids
        .iter()
        .map(|(id, name, color)| LiveChannel {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
            color_index: *color,
        })
        .collect();
    Live {
        channels,
        slots: BTreeMap::new(),
    }
}

fn starts(book: &UsageBook, range: StatsRange, today: LocalDate) -> Vec<String> {
    let h = book.history(range, today, &Live::default());
    h.buckets.into_iter().map(|b| b.start).collect()
}

#[test]
fn day_ranges_end_today_and_cross_leap_february() {
    let book = UsageBook::default();
    let s7 = starts(&book, StatsRange::Days7, d(2028, 3, 2));
    assert_eq!(s7.len(), 7);
    assert_eq!(s7.first().unwrap(), "2028-02-25");
    assert!(s7.contains(&"2028-02-29".to_owned()));
    assert_eq!(s7.last().unwrap(), "2028-03-02");
    let s30 = starts(&book, StatsRange::Days30, d(2027, 1, 5));
    assert_eq!(s30.len(), 30);
    assert_eq!(
        (s30[0].as_str(), s30[29].as_str()),
        ("2026-12-07", "2027-01-05")
    );
}

#[test]
fn twelve_months_include_the_current_one_across_new_year() {
    let book = UsageBook::default();
    let jan = starts(&book, StatsRange::Months12, d(2027, 1, 31));
    assert_eq!(jan.len(), 12);
    assert_eq!((jan[0].as_str(), jan[11].as_str()), ("2026-02", "2027-01"));
    let dec = starts(&book, StatsRange::Months12, d(2026, 12, 6));
    assert_eq!((dec[0].as_str(), dec[11].as_str()), ("2026-01", "2026-12"));
    let leap = starts(&book, StatsRange::Months12, d(2028, 2, 29));
    assert_eq!(
        (leap[0].as_str(), leap[11].as_str()),
        ("2027-03", "2028-02")
    );
}

#[test]
fn totals_are_range_sums_and_future_dates_are_hidden() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    book.add(A, today, (10, 1));
    book.add(A, plus(today, -6), (5, 0));
    book.add(A, plus(today, -7), (1_000, 0));
    book.add(A, plus(today, 1), (77, 7));
    book.add(B, plus(today, -20), (3, 3));
    let h = book.history(StatsRange::Days7, today, &live(&[(A, "Wi-Fi", 2)]));
    assert_eq!(
        h.channels.len(),
        2,
        "B is idle in the range but still listed"
    );
    assert_eq!((h.totals[0].down_bytes, h.totals[0].up_bytes), (15, 1));
    assert_eq!((h.totals[1].down_bytes, h.totals[1].up_bytes), (0, 0));
    assert_eq!(h.buckets[0].values[0].down_bytes, 5);
    assert_eq!(h.buckets[6].values[0].down_bytes, 10);
    assert!(h.buckets.iter().all(|b| b.values.len() == 2));
    let m = book.history(StatsRange::Months12, today, &Live::default());
    let month_sum = |i: usize| {
        m.buckets[i]
            .values
            .iter()
            .map(|v| v.down_bytes)
            .sum::<u64>()
    };
    assert_eq!(
        (month_sum(10), month_sum(11)),
        (1_008, 10),
        "Nov, Dec without Dec 7"
    );
}

#[test]
fn channels_order_names_and_colours() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    for id in [A, B, C] {
        book.add(id, today, (1, 0));
    }
    book.set_name(A, "Old name");
    book.set_name(B, "zeta");
    book.set_name(C, "Alpha");
    let mut view = live(&[(A, "Renamed", 5)]);
    view.slots.insert(B.to_owned(), 6);
    let h = book.history(StatsRange::Days7, today, &view);
    let got: Vec<_> = h
        .channels
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str(), c.connected, c.color_index))
        .collect();
    assert_eq!(
        got,
        vec![
            (A, "Renamed", true, 5),
            (C, "Alpha", false, 1),
            (B, "zeta", false, 6),
        ]
    );
}

#[test]
fn empty_book_or_only_zeros_is_the_empty_form() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    assert_eq!(book.add(A, today, (0, 0)), Added::Nothing);
    book.channels.insert(
        B.to_owned(),
        ChannelUsage {
            last_name: "B".to_owned(),
            days: BTreeMap::from([(today, (0, 0))]),
        },
    );
    let h = book.history(StatsRange::Days30, today, &live(&[(B, "B", 0)]));
    assert!(h.channels.is_empty() && h.totals.is_empty());
    assert_eq!(h.buckets.len(), 30);
    assert!(h.buckets.iter().all(|b| b.values.is_empty()));
    assert_eq!(h.range, StatsRange::Days30);
}

#[test]
fn prune_keeps_exactly_400_days_and_near_future_dates() {
    let today = d(2027, 1, 10);
    let mut book = UsageBook::default();
    for offset in -405..=405 {
        book.add(A, plus(today, offset), (1, 0));
    }
    book.add(B, plus(today, -400), (1, 0));
    book.prune(today);
    let days = &book.channels[A].days;
    assert_eq!(days.keys().next(), Some(&plus(today, -399)));
    assert_eq!(days.keys().next_back(), Some(&plus(today, 400)));
    assert_eq!(days.range(..=today).count(), 400);
    assert!(
        !book.channels.contains_key(B),
        "a record with no days left goes"
    );
}

#[test]
fn sums_saturate_and_wire_values_stay_below_2_pow_53() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    book.add(A, today, (u64::MAX, MAX_UI_BYTES + 5));
    book.add(A, today, (u64::MAX, 1));
    book.add(A, plus(today, -1), (u64::MAX, 0));
    assert_eq!(book.channels[A].days[&today], (u64::MAX, MAX_UI_BYTES + 6));
    let h = book.history(StatsRange::Days7, today, &Live::default());
    assert_eq!(h.totals[0].down_bytes, MAX_UI_BYTES);
    assert_eq!(h.totals[0].up_bytes, MAX_UI_BYTES);
    assert_eq!(h.buckets[6].values[0].down_bytes, MAX_UI_BYTES);
}

#[test]
fn the_65th_channel_is_not_recorded() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    for n in 0..MAX_CHANNELS {
        assert_eq!(book.add(&format!("ch{n}"), today, (1, 0)), Added::Counted);
    }
    assert_eq!(book.add("one more", today, (1, 0)), Added::Full);
    assert_eq!(book.add("ch0", today, (1, 0)), Added::Counted);
    assert_eq!(book.channels.len(), MAX_CHANNELS);
}

#[test]
fn baseline_counts_each_byte_of_the_ledger_once() {
    let mut base = Baseline::default();
    let snap = |a: (u64, u64), b: (u64, u64)| HashMap::from([(A.to_owned(), a), (B.to_owned(), b)]);
    let mut first = base.advance(snap((100, 10), (0, 0)));
    first.sort();
    assert_eq!(first, vec![(A.to_owned(), (100, 10))]);
    assert!(base.advance(snap((100, 10), (0, 0))).is_empty());
    let mut second = base.advance(snap((150, 10), (7, 3)));
    second.sort();
    assert_eq!(
        second,
        vec![(A.to_owned(), (50, 0)), (B.to_owned(), (7, 3))]
    );
    // A value below the baseline counts 0 in that direction and becomes the new baseline.
    assert_eq!(
        base.advance(snap((40, 12), (7, 3))),
        vec![(A.to_owned(), (0, 2))]
    );
    assert_eq!(
        base.advance(snap((45, 12), (7, 3))),
        vec![(A.to_owned(), (5, 0))]
    );
    let mut cleared = Baseline::at(snap((45, 12), (7, 3)));
    assert_eq!(
        cleared.advance(snap((46, 12), (7, 3))),
        vec![(A.to_owned(), (1, 0))]
    );
}

fn guid(n: usize) -> String {
    format!("{{{n:08x}-0000-4000-8000-000000000000}}")
}

#[test]
fn sixteen_channels_of_400_days_stay_under_2_mb() {
    let today = d(2026, 12, 6);
    let mut book = UsageBook::default();
    for n in 0..16 {
        for offset in 0..400 {
            book.add(&guid(n), plus(today, -offset), (u64::MAX, u64::MAX));
        }
        book.set_name(&guid(n), &"N".repeat(256));
    }
    let file = UsageFile::from_book(&book);
    assert!(file.is_valid());
    let bytes = serde_json::to_vec_pretty(&file).unwrap();
    assert!(bytes.len() <= 2 * 1024 * 1024, "{} bytes", bytes.len());
    let back: UsageFile = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(back.into_book(), book);
}

fn file_json(days: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "version": 1, "channels": { A: { "lastName": "Wi-Fi", "days": days } } })
}

fn parses_valid(value: serde_json::Value) -> bool {
    serde_json::from_value::<UsageFile>(value).is_ok_and(|f| f.is_valid())
}

#[test]
fn file_checks_dates_fields_ids_and_counts() {
    assert!(parses_valid(file_json(
        serde_json::json!({ "2028-02-29": [1, 2] })
    )));
    for bad in ["2027-02-29", "2026-13-01", "2026-1-01", "x"] {
        assert!(
            !parses_valid(file_json(serde_json::json!({ bad: [1, 2] }))),
            "{bad}"
        );
    }
    let mut extra = file_json(serde_json::json!({}));
    extra["channels"][A]["colour"] = serde_json::json!(1);
    assert!(!parses_valid(extra));
    let short_id =
        serde_json::json!({ "version": 1, "channels": { "{x}": { "lastName": "", "days": {} } } });
    assert!(!parses_valid(short_id));
    let mut book = UsageBook::default();
    for n in 0..=MAX_CHANNELS {
        book.channels.insert(guid(n), ChannelUsage::default());
    }
    assert!(!UsageFile::from_book(&book).is_valid());
    assert_eq!(
        parse_date(&format_date(d(2026, 12, 6))),
        Some(d(2026, 12, 6))
    );
}
