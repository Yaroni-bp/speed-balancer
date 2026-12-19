use std::time::{Duration, Instant};

use super::*;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

fn set(ids: &[&str]) -> Vec<(ChannelId, bool)> {
    ids.iter().map(|id| ((*id).to_owned(), true)).collect()
}

fn feed_n(est: &mut WeightEstimator, id: &str, bps: u64, n: u32) {
    (0..n).for_each(|_| est.feed(id, bps));
}

/// Two channels measured at 4 MiB/s and 1 MiB/s.
fn measured_pair() -> WeightEstimator {
    let mut est = WeightEstimator::new();
    feed_n(&mut est, "a", 4 * MIB, MIN_LOADED_SAMPLES);
    feed_n(&mut est, "b", MIB, MIN_LOADED_SAMPLES);
    est
}

#[test]
fn equal_until_every_healthy_channel_has_ten_loaded_samples() {
    let mut est = WeightEstimator::new();
    let ab = set(&["a", "b"]);
    assert_eq!(est.weights(&ab), vec![EQUAL_WEIGHT; 2], "fresh session");
    feed_n(&mut est, "a", 4 * MIB, 50);
    feed_n(&mut est, "b", MIB, MIN_LOADED_SAMPLES - 1);
    // Probe-sized traffic is not a loaded sample.
    feed_n(&mut est, "b", LOADED_BPS - 1, 100);
    assert_eq!(est.weights(&ab), vec![EQUAL_WEIGHT; 2]);
    est.feed("b", MIB);
    assert_eq!(est.weights(&ab), vec![4096, 1024]);
}

#[test]
fn probe_only_traffic_before_start_does_not_matter() {
    // A fresh estimator per session: the probe-only channel weighs the same as the default one.
    let mut est = WeightEstimator::new();
    est.feed("default", 50 * MIB);
    est.feed("phone", 2 * KIB);
    assert_eq!(est.weights(&set(&["default", "phone"])), vec![1000, 1000]);
}

#[test]
fn ewma_has_a_thirty_second_half_life() {
    let mut est = WeightEstimator::new();
    feed_n(&mut est, "a", 1000 * KIB, MIN_LOADED_SAMPLES);
    feed_n(&mut est, "a", 3000 * KIB, 30);
    let w = est.weights(&set(&["a"]))[0];
    assert!((1990..=2010).contains(&w), "half way after 30 samples: {w}");
}

#[test]
fn floor_is_a_tenth_of_the_largest_after_the_clamp() {
    let mut est = WeightEstimator::new();
    feed_n(&mut est, "fast", GIB, MIN_LOADED_SAMPLES);
    feed_n(&mut est, "slow", LOADED_BPS, MIN_LOADED_SAMPLES);
    let w = est.weights(&set(&["fast", "slow"]));
    assert_eq!(w, vec![MAX_WEIGHT, MAX_WEIGHT / 10]);
}

#[test]
fn a_never_loaded_channel_keeps_everything_equal() {
    // 1 KiB/s next to 1 GiB/s: the slow one is never measured, so nobody is.
    let mut est = WeightEstimator::new();
    feed_n(&mut est, "fast", GIB, 100);
    feed_n(&mut est, "slow", KIB, 100);
    assert_eq!(est.weights(&set(&["fast", "slow"])), vec![EQUAL_WEIGHT; 2]);
}

#[test]
fn unhealthy_keeps_its_estimate_and_unmeasured_unhealthy_gets_the_floor() {
    let mut est = measured_pair();
    est.feed("c", MIB);
    let channels = vec![
        ("a".to_owned(), true),
        ("b".to_owned(), false),
        ("c".to_owned(), false),
    ];
    assert_eq!(est.weights(&channels), vec![4096, 1024, 409]);
}

#[test]
fn a_new_healthy_channel_means_equal_until_measured() {
    let mut est = measured_pair();
    assert_eq!(est.weights(&set(&["a", "b", "c"])), vec![EQUAL_WEIGHT; 3]);
    feed_n(&mut est, "c", 2 * MIB, MIN_LOADED_SAMPLES);
    assert_eq!(est.weights(&set(&["a", "b", "c"])), vec![4096, 1024, 2048]);
}

#[test]
fn resend_on_switch_or_large_drift_at_most_every_ten_seconds() {
    let t0 = Instant::now();
    let s = Duration::from_secs(1);
    let mut est = WeightEstimator::new();
    est.weights(&set(&["a", "b"]));
    est.mark_sent(t0);
    let sent = vec![EQUAL_WEIGHT; 2];
    // Measured at ~1 MiB/s each: no value moved 25 %, but the equal→measured switch resends.
    feed_n(&mut est, "a", 1100 * KIB, MIN_LOADED_SAMPLES);
    feed_n(&mut est, "b", 1000 * KIB, MIN_LOADED_SAMPLES);
    let w = est.weights(&set(&["a", "b"]));
    assert!(!est.needs_resend(&sent, t0 + 9 * s), "rate limit");
    assert!(est.needs_resend(&sent, t0 + 10 * s));
    // Within 25 %: nothing, however long.
    feed_n(&mut est, "a", 1300 * KIB, 200);
    let near = est.weights(&set(&["a", "b"]));
    assert!(near[0] * 4 <= w[0] * 5);
    assert!(!est.needs_resend(&w, t0 + 100 * s));
    // Above 25 %: resend once the interval has passed.
    feed_n(&mut est, "a", 4 * MIB, 200);
    est.weights(&set(&["a", "b"]));
    assert!(est.needs_resend(&w, t0 + 101 * s));
    assert!(!est.needs_resend(&w, t0 + 105 * s), "counted as sent");
}

#[test]
fn oscillating_weights_resend_at_most_once_per_ten_seconds() {
    let t0 = Instant::now();
    let mut est = measured_pair();
    let mut sent = est.weights(&set(&["a", "b"]));
    let mut resends = Vec::new();
    for sec in 0..120_u64 {
        let factor = if sec % 2 == 0 { 13 } else { 7 };
        // Big swings so the EWMA really crosses 25 %.
        feed_n(&mut est, "a", 4 * MIB * factor, 20);
        let w = est.weights(&set(&["a", "b"]));
        if est.needs_resend(&sent, t0 + Duration::from_secs(sec)) {
            resends.push(sec);
            sent = w;
        }
    }
    assert!(!resends.is_empty());
    assert!(resends.windows(2).all(|p| p[1] - p[0] >= 10), "{resends:?}");
}

#[test]
fn bad_rates_never_give_a_bad_weight() {
    let mut est = WeightEstimator::new();
    for bps in [0, u64::MAX, MAX_PLAUSIBLE_BPS + 1] {
        feed_n(&mut est, "a", bps, 20);
    }
    assert!(!est.channels.contains_key("a"), "dropped, not counted");
    assert_eq!(
        counter_rate(500, 100, 1_000),
        None,
        "backwards / reset / wrap"
    );
    assert_eq!(counter_rate(100, 500, 0), None);
    assert_eq!(counter_rate(100, 500, -5), None);
    assert_eq!(counter_rate(0, u64::MAX, 1), Some(u64::MAX), "saturates");
    assert_eq!(
        counter_rate(1_000, 1_000 + 3 * MIB, 2_000),
        Some(3 * MIB / 2)
    );
    assert_eq!(to_weight(f64::NAN), 1);
    assert_eq!(to_weight(f64::INFINITY), MAX_WEIGHT);
    assert_eq!(to_weight(-5.0), 1);
}

#[test]
fn sixteen_channels_all_in_range() {
    let mut est = WeightEstimator::new();
    let ids: Vec<String> = (0..16).map(|i| format!("ch{i}")).collect();
    for (i, id) in ids.iter().enumerate() {
        let bps = if i == 0 {
            MAX_PLAUSIBLE_BPS
        } else {
            LOADED_BPS << (i % 12)
        };
        feed_n(&mut est, id, bps, MIN_LOADED_SAMPLES);
    }
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let w = est.weights(&set(&refs));
    assert_eq!(w.len(), 16);
    let max = *w.iter().max().unwrap();
    assert_eq!(max, MAX_WEIGHT);
    assert!(
        w.iter().all(|&x| (max / 10..=MAX_WEIGHT).contains(&x)),
        "{w:?}"
    );
}
