use super::*;

const GIB: u64 = 1 << 30;

/// A one-range list (array literals of one range trip clippy's single_range_in_vec_init).
fn one(r: Range<u64>) -> Vec<Range<u64>> {
    vec![r]
}

fn set(ranges: &[Range<u64>]) -> RangeSet {
    let mut s = RangeSet::new();
    for r in ranges {
        s.insert(r.clone());
    }
    s
}

#[test]
fn insert_merges_overlapping_and_touching() {
    let s = set(&[10..20, 30..40, 20..25, 0..5, 5..6]);
    assert_eq!(s.ranges(), &[0..6, 10..25, 30..40]);
    let s = set(&[10..20, 30..40, 15..35]);
    assert_eq!(s.ranges(), one(10..40));
    let s = set(&[10..20, 12..14, 0..0]);
    assert_eq!(s.ranges(), one(10..20));
    assert_eq!(s.total(), 10);
}

#[test]
fn insert_is_idempotent() {
    let mut s = set(&one(0..100));
    s.insert(0..100);
    s.insert(40..60);
    assert_eq!(s.total(), 100);
    assert_eq!(s.ranges(), one(0..100));
}

#[test]
fn subtract_cuts_holes_and_ends() {
    let mut s = set(&one(0..100));
    s.subtract(40..60);
    assert_eq!(s.ranges(), &[0..40, 60..100]);
    s.subtract(0..10);
    s.subtract(90..200);
    assert_eq!(s.ranges(), &[10..40, 60..90]);
    s.subtract(30..70);
    assert_eq!(s.ranges(), &[10..30, 70..90]);
    s.subtract(200..300);
    s.subtract(50..50);
    assert_eq!(s.total(), 40);
}

#[test]
fn gaps_lists_uncovered_parts_of_window() {
    let s = set(&[10..20, 30..40]);
    assert_eq!(s.gaps(0..50), vec![0..10, 20..30, 40..50]);
    assert_eq!(s.gaps(15..35), vec![20..30]);
    assert_eq!(s.gaps(10..20), Vec::<Range<u64>>::new());
    assert_eq!(RangeSet::new().gaps(5..9), vec![5..9]);
}

#[test]
fn covers_needs_one_containing_range() {
    let s = set(&[10..20, 20..30, 40..50]);
    assert!(s.covers(&(10..30)));
    assert!(s.covers(&(45..50)));
    assert!(!s.covers(&(25..45)));
    assert!(!s.covers(&(0..1)));
    assert!(s.covers(&(7..7)));
}

#[test]
fn ranges_beyond_4_gib_use_full_u64() {
    let mut s = set(&[0..5 * GIB, 5 * GIB..6 * GIB]);
    assert_eq!(s.ranges(), one(0..6 * GIB));
    s.subtract(4 * GIB + 1..4 * GIB + 2);
    assert_eq!(s.total(), 6 * GIB - 1);
    assert_eq!(s.gaps(0..6 * GIB), vec![4 * GIB + 1..4 * GIB + 2]);
    assert!(s.covers(&(4 * GIB + 2..6 * GIB)));
}
