use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use super::*;
use crate::ipc::MAX_WEIGHT;

const MIN: Duration = Duration::from_secs(60);

fn spec(n: u32, weight: u32, healthy: bool, is_default: bool) -> ChannelSpec {
    ChannelSpec {
        luid: u64::from(n) * 1000,
        if_index: n,
        weight,
        healthy,
        is_default,
        limit_bps: None,
        close_flows: false,
    }
}

fn addr(last: u8, port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, last)), port)
}

fn assigner(balancing: Balancing, specs: &[ChannelSpec]) -> Assigner {
    let mut a = Assigner::new(balancing);
    a.set_channels(specs);
    a
}

fn two_equal() -> [ChannelSpec; 2] {
    [spec(1, 100, true, true), spec(2, 100, true, false)]
}

#[test]
fn compatible_reuses_channel_within_ttl_and_spreads_new_ips() {
    let t0 = Instant::now();
    let mut a = assigner(Balancing::Compatible, &two_equal());
    let first = a.assign(addr(1, 443), t0).unwrap();
    assert_ne!(a.assign(addr(2, 443), t0), Some(first));
    for minute in [1, 5, 9] {
        assert_eq!(a.assign(addr(1, 80), t0 + MIN * minute), Some(first));
    }
    // Refreshed at 9 min, so still kept at 18 min.
    assert_eq!(a.assign(addr(1, 80), t0 + MIN * 18), Some(first));
}

#[test]
fn compatible_forgets_after_ttl() {
    let t0 = Instant::now();
    let mut a = assigner(Balancing::Compatible, &two_equal());
    let x = a.assign(addr(1, 443), t0).unwrap(); // 1st pick
    let y = a.assign(addr(2, 443), t0).unwrap(); // 2nd pick
    assert_eq!(a.assign(addr(3, 443), t0), Some(x)); // 3rd pick
    // A's entry expired: it gets the next weighted pick (y) instead of x.
    assert_eq!(a.assign(addr(1, 443), t0 + STICKY_TTL), Some(y));
}

#[test]
fn compatible_fails_over_to_another_healthy_channel() {
    let t0 = Instant::now();
    let specs = [
        spec(1, 100, true, true),
        spec(2, 100, true, false),
        spec(3, 100, true, false),
    ];
    let mut a = assigner(Balancing::Compatible, &specs);
    let first = a.assign(addr(1, 443), t0).unwrap();
    let mut changed = specs;
    changed
        .iter_mut()
        .filter(|s| s.if_index == first)
        .for_each(|s| s.healthy = false);
    a.set_channels(&changed);
    let moved = a.assign(addr(1, 443), t0 + MIN).unwrap();
    assert_ne!(moved, first);
    // The new channel is sticky too, and stays when the old one comes back.
    a.set_channels(&specs);
    assert_eq!(a.assign(addr(1, 443), t0 + MIN * 2), Some(moved));
}

#[test]
fn max_speed_spreads_by_weight_without_stickiness() {
    let t0 = Instant::now();
    let specs = [spec(1, 200, true, true), spec(2, 100, true, false)];
    let mut a = assigner(Balancing::MaxSpeed, &specs);
    let picks: Vec<_> = (0..300)
        .map(|_| a.assign(addr(1, 443), t0).unwrap())
        .collect();
    assert_eq!(picks.iter().filter(|&&p| p == 1).count(), 200);
    assert_eq!(picks.iter().filter(|&&p| p == 2).count(), 100);
    assert!(picks[..3].contains(&1) && picks[..3].contains(&2));
}

#[test]
fn balancing_change_keeps_assigned_ips() {
    let t0 = Instant::now();
    let mut a = assigner(Balancing::Compatible, &two_equal());
    let first = a.assign(addr(1, 443), t0).unwrap();
    a.set_balancing(Balancing::MaxSpeed);
    a.assign(addr(1, 443), t0);
    a.assign(addr(9, 443), t0);
    a.set_balancing(Balancing::Compatible);
    assert_eq!(a.assign(addr(1, 443), t0 + MIN), Some(first));
}

#[test]
fn dns_goes_to_default_while_healthy_else_best_healthy() {
    let t0 = Instant::now();
    let specs = [
        spec(1, 50, true, false),
        spec(2, 10, true, true),
        spec(3, 90, true, false),
    ];
    for balancing in [Balancing::Compatible, Balancing::MaxSpeed] {
        let mut a = assigner(balancing, &specs);
        assert!((0..5).all(|i| a.assign(addr(i, 53), t0) == Some(2)));
    }
    let mut down = specs;
    down[1].healthy = false;
    let mut a = assigner(Balancing::Compatible, &down);
    assert!((0..5).all(|i| a.assign(addr(i, 53), t0) == Some(3)));
}

#[test]
fn fewer_than_two_healthy_pauses_and_uses_the_healthy_one() {
    let t0 = Instant::now();
    let specs = [spec(1, 100, false, true), spec(2, 100, true, false)];
    let mut a = assigner(Balancing::MaxSpeed, &specs);
    assert_eq!(a.state(), HelperState::Paused);
    assert!((0..10).all(|i| a.assign(addr(i, 443), t0) == Some(2)));
    assert_eq!(a.assign(addr(1, 53), t0), Some(2));
    a.set_channels(&two_equal());
    assert_eq!(a.state(), HelperState::Active);
    // None healthy: traffic still goes out on the default channel.
    a.set_channels(&[spec(1, 100, false, false), spec(2, 100, false, true)]);
    assert_eq!(a.assign(addr(1, 443), t0), Some(2));
}

#[test]
fn no_channels_means_no_assignment() {
    let mut a = Assigner::new(Balancing::Compatible);
    assert_eq!(a.assign(addr(1, 443), Instant::now()), None);
}

fn many(i: usize) -> SocketAddr {
    let n = u32::try_from(i).unwrap();
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n)), 443)
}

#[test]
fn full_sticky_table_is_swept_once_per_interval_and_still_assigns() {
    let t0 = Instant::now();
    let mut a = assigner(Balancing::Compatible, &two_equal());
    for i in 0..MAX_STICKY {
        a.assign(many(i), t0);
    }
    assert_eq!(a.sticky.len(), MAX_STICKY);
    let swept = a.last_prune;
    // Full of fresh IPs: a new IP is served but not remembered, and no sweep runs.
    let t1 = t0 + Duration::from_secs(1);
    assert!(a.assign(addr(1, 443), t1).is_some());
    assert_eq!(a.last_prune, swept);
    assert!(!a.sticky.contains_key(&addr(1, 443).ip()));
    // After the interval one sweep runs; nothing expired yet, so the table stays full.
    let t2 = t0 + FULL_PRUNE_INTERVAL;
    assert!(a.assign(addr(2, 443), t2).is_some());
    assert_eq!(a.last_prune, Some(t2));
    assert_eq!(a.sticky.len(), MAX_STICKY);
    // Once the entries expire, the next sweep frees room and new IPs are kept again.
    let t3 = t0 + STICKY_TTL + FULL_PRUNE_INTERVAL;
    a.assign(addr(3, 443), t3);
    assert_eq!(a.sticky.len(), 1);
}

#[test]
fn weight_only_set_channels_keeps_compatible_sticky_entries() {
    let t0 = Instant::now();
    let specs = [
        spec(1, 1000, true, true),
        spec(2, 1000, true, false),
        spec(3, 1000, true, false),
    ];
    let mut a = assigner(Balancing::Compatible, &specs);
    let kept: Vec<_> = (1..=9)
        .map(|i| a.assign(addr(i, 443), t0).unwrap())
        .collect();
    let mut reweighted = specs;
    reweighted[0].weight = 100_000;
    reweighted[2].weight = 10_000;
    a.set_channels(&reweighted);
    assert_eq!(a.sticky.len(), 9);
    let after: Vec<_> = (1..=9)
        .map(|i| a.assign(addr(i, 443), t0 + MIN).unwrap())
        .collect();
    assert_eq!(after, kept);
}

#[test]
fn max_weights_never_overflow_and_unhealthy_gets_no_flows() {
    const PICKS: u32 = 10_000_000;
    let t0 = Instant::now();
    let specs: Vec<ChannelSpec> = (1..=16)
        .map(|n| spec(n, MAX_WEIGHT, n != 16, n == 1))
        .collect();
    let mut a = assigner(Balancing::MaxSpeed, &specs);
    let mut counts = [0_u32; 17];
    for _ in 0..PICKS {
        let picked = a.assign(addr(1, 443), t0).unwrap();
        counts[usize::try_from(picked).unwrap()] += 1;
    }
    assert_eq!(counts[16], 0, "unhealthy channel, whatever its weight");
    let expected = PICKS / 15;
    assert!(counts[1..16].iter().all(|&c| c.abs_diff(expected) <= 1));
    let bound = 16 * i64::from(MAX_WEIGHT);
    assert!(a.slots.iter().all(|s| s.current.abs() <= bound));
}
