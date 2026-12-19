use super::*;

const T0: i64 = 1_800_000_000_000;
const MIB: u64 = 1024 * 1024;
const EPS: f64 = 1e-9;

fn ch(id: &str) -> ChannelId {
    id.to_owned()
}

/// `per_sec` bytes on `channel` once a second for the 3 s before `at`.
fn feed(m: &mut Meter, channel: &str, per_sec: u64, at: i64) {
    for back in 0..SPEED_WINDOW_SECS {
        m.push(&ch(channel), per_sec, at - back * MS_PER_SEC);
    }
}

#[test]
fn one_channel_has_speed_but_no_gain() {
    let mut m = Meter::new();
    feed(&mut m, "a", 3 * MIB, T0);
    let tick = m.tick(T0);
    assert_eq!(tick.total_bps, 3 * MIB);
    assert_eq!(tick.gain, None);
    assert_eq!(tick.channels.len(), 1);
    assert!((tick.channels[0].share - 1.0).abs() < EPS);
}

#[test]
fn two_channels_give_total_over_best() {
    let mut m = Meter::new();
    feed(&mut m, "wifi", 3 * MIB, T0);
    feed(&mut m, "eth", MIB, T0);
    let tick = m.tick(T0);
    assert_eq!(tick.total_bps, 4 * MIB);
    assert!((tick.gain.unwrap() - 4.0 / 3.0).abs() < EPS);
    let ids: Vec<&str> = tick.channels.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["eth", "wifi"]);
    assert!((tick.channels[0].share - 0.25).abs() < EPS);
    assert!((tick.channels[1].share - 0.75).abs() < EPS);
}

#[test]
fn channel_idle_for_over_10_s_drops_gain() {
    let mut m = Meter::new();
    m.push(&ch("eth"), MIB, T0 - GAIN_WINDOW_MS - MS_PER_SEC);
    feed(&mut m, "wifi", MIB, T0);
    let tick = m.tick(T0);
    assert_eq!(tick.gain, None);
    assert_eq!(tick.channels.len(), 1);
}

#[test]
fn recent_traffic_keeps_channel_listed_but_zero_best_means_no_gain() {
    let mut m = Meter::new();
    m.push(&ch("a"), MIB, T0 - 5 * MS_PER_SEC);
    m.push(&ch("b"), MIB, T0 - 6 * MS_PER_SEC);
    m.push(&ch("c"), 0, T0);
    let tick = m.tick(T0);
    assert_eq!(tick.channels.len(), 2);
    assert_eq!(tick.total_bps, 0);
    assert_eq!(tick.gain, None);
    assert!(tick.channels.iter().all(|c| c.share.abs() < EPS));
}

#[test]
fn large_counts_do_not_overflow() {
    let mut m = Meter::new();
    m.push(&ch("a"), u64::MAX, T0);
    m.push(&ch("a"), u64::MAX, T0);
    m.push(&ch("b"), 6 * 1024 * MIB, T0);
    let tick = m.tick(T0);
    assert_eq!(tick.channels[0].bps, u64::MAX / 3);
    assert!(tick.gain.is_some());
}
