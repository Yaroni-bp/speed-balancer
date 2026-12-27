use super::*;

const GIB: u64 = 1 << 30;

fn v(etag: Option<&str>, last_modified: Option<&str>, size: Option<u64>) -> Validators {
    Validators {
        etag: etag.map(str::to_owned),
        last_modified: last_modified.map(str::to_owned),
        size,
    }
}

const DATE: &str = "Wed, 21 Oct 2026 07:28:00 GMT";
const OTHER_DATE: &str = "Thu, 22 Oct 2026 07:28:00 GMT";

#[test]
fn continues_when_all_saved_validators_match() {
    let saved = v(Some("\"abc\""), Some(DATE), Some(5 * GIB));
    assert_eq!(decide(&saved, &saved.clone()), ResumeDecision::Continue);
    let weak = v(Some("W/\"abc\""), Some(DATE), Some(5 * GIB));
    assert_eq!(decide(&saved, &weak), ResumeDecision::Continue);
    let only_size = v(None, None, Some(10));
    let now = v(Some("\"new\""), Some(DATE), Some(10));
    assert_eq!(decide(&only_size, &now), ResumeDecision::Continue);
}

#[test]
fn restarts_when_any_validator_differs() {
    let saved = v(Some("\"abc\""), Some(DATE), Some(5 * GIB));
    let cases = [
        v(Some("\"abd\""), Some(DATE), Some(5 * GIB)),
        v(Some("\"abc\""), Some(OTHER_DATE), Some(5 * GIB)),
        v(Some("\"abc\""), Some(DATE), Some(5 * GIB + 1)),
    ];
    for now in cases {
        assert_eq!(decide(&saved, &now), ResumeDecision::Restart, "{now:?}");
    }
}

#[test]
fn restarts_when_a_saved_validator_is_now_missing() {
    let saved = v(Some("\"abc\""), Some(DATE), Some(100));
    let cases = [
        v(None, Some(DATE), Some(100)),
        v(Some("\"abc\""), None, Some(100)),
        v(Some("\"abc\""), Some(DATE), None),
    ];
    for now in cases {
        assert_eq!(decide(&saved, &now), ResumeDecision::Restart, "{now:?}");
    }
}

#[test]
fn contradicts_only_when_a_field_both_sides_have_differs() {
    let saved = v(Some("\"abc\""), Some(DATE), Some(100));
    for other in [
        v(Some("\"abd\""), Some(DATE), None),
        v(Some("\"abc\""), Some(OTHER_DATE), None),
        v(None, Some(OTHER_DATE), None),
        v(Some("\"abd\""), None, None),
    ] {
        assert!(contradicts(&saved, &other), "{other:?}");
    }
    for same in [
        saved.clone(),
        v(Some("W/\"abc\""), Some(DATE), None),
        v(None, Some(DATE), None),
        v(None, None, None),
    ] {
        assert!(!contradicts(&saved, &same), "{same:?}");
    }
    assert!(!contradicts(&v(None, None, Some(100)), &saved));
}

#[test]
fn restore_done_accepts_valid_pairs_over_4_gib() {
    let saved = [[0, 10], [5 * GIB, 6 * GIB], [10, 20]];
    let done = restore_done(&saved, 6 * GIB).unwrap();
    assert_eq!(done.ranges(), &[0..20, 5 * GIB..6 * GIB]);
    assert_eq!(save_done(&done), vec![[0, 20], [5 * GIB, 6 * GIB]]);
    assert_eq!(restore_done(&[], 0), Some(RangeSet::new()));
}

#[test]
fn restore_done_rejects_empty_reversed_or_oversized_pairs() {
    for bad in [[5, 5], [9, 3], [0, 101]] {
        assert_eq!(restore_done(&[[0, 1], bad], 100), None, "{bad:?}");
    }
}
