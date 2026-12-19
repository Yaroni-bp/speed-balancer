use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use super::*;

const MIN: Duration = Duration::from_secs(60);

fn spec(n: u32, healthy: bool, is_default: bool) -> ChannelSpec {
    ChannelSpec {
        luid: u64::from(n) * 1000,
        if_index: n,
        weight: 1000,
        healthy,
        is_default,
        limit_bps: None,
        close_flows: false,
    }
}

fn three() -> [ChannelSpec; 3] {
    [
        spec(1, true, true),
        spec(2, true, false),
        spec(3, true, false),
    ]
}

fn addr(last: u8) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, last)), 443)
}

/// Assigns 1..=9 under Compatible and returns each IP's channel.
fn sticky_picks(a: &mut Assigner, now: Instant) -> Vec<ChannelIdx> {
    (1..=9).map(|i| a.assign(addr(i), now).unwrap()).collect()
}

fn capped(mut s: ChannelSpec) -> ChannelSpec {
    s.healthy = false;
    s.close_flows = true;
    s
}

#[test]
fn limit_only_and_weight_only_updates_are_in_place_and_keep_sticky_entries() {
    let t0 = Instant::now();
    let old = three();
    let mut limited = old;
    limited[1].limit_bps = Some(1_000_000);
    let mut reweighted = old;
    reweighted[0].weight = 50_000;
    for new in [limited, reweighted] {
        assert_eq!(classify_update(&old, &new), UpdateKind::InPlace);
        assert!(closing_luids(&old, &new).is_empty());
        let mut a = Assigner::new(Balancing::Compatible);
        a.set_channels(&old);
        let kept = sticky_picks(&mut a, t0);
        a.set_channels(&new);
        assert_eq!(a.sticky.len(), 9);
        assert_eq!(sticky_picks(&mut a, t0 + MIN), kept);
    }
}

#[test]
fn healthy_true_to_false_keeps_open_flows_and_only_stops_new_flows() {
    let t0 = Instant::now();
    let old = three();
    let mut ineligible = old;
    ineligible[2].healthy = false;
    assert_eq!(classify_update(&old, &ineligible), UpdateKind::InPlace);
    assert!(closing_luids(&old, &ineligible).is_empty(), "FR-056");
    let mut a = Assigner::new(Balancing::MaxSpeed);
    a.set_channels(&ineligible);
    assert!((0..30).all(|i| a.assign(addr(i), t0) != Some(3)));
    // Back to eligible: new flows only, still nothing closes.
    assert!(closing_luids(&ineligible, &old).is_empty());
}

#[test]
fn only_close_flows_true_closes_and_forgets_only_that_channel() {
    let t0 = Instant::now();
    let old = three();
    let mut new = old;
    new[1] = capped(new[1]);
    assert_eq!(classify_update(&old, &new), UpdateKind::InPlace);
    assert_eq!(closing_luids(&old, &new), vec![2000]);
    let mut a = Assigner::new(Balancing::Compatible);
    a.set_channels(&old);
    let kept = sticky_picks(&mut a, t0);
    a.set_channels(&new);
    a.forget(2000);
    assert!(a.sticky.values().all(|s| s.luid != 2000));
    let others = kept.iter().filter(|&&c| c != 2).count();
    assert_eq!(a.sticky.len(), others);
}

#[test]
fn added_removed_reindexed_or_moved_default_is_structural_reorder_is_not() {
    let old = three();
    let added = [old[0], old[1], old[2], spec(4, true, false)];
    let removed = [old[0], old[1]];
    let mut reindexed = old;
    reindexed[2].if_index = 9;
    let mut moved = old;
    moved[0].is_default = false;
    moved[1].is_default = true;
    for new in [&added[..], &removed[..], &reindexed[..], &moved[..]] {
        assert_eq!(classify_update(&old, new), UpdateKind::Structural);
    }
    let reordered = [old[2], old[0], old[1]];
    assert_eq!(classify_update(&old, &reordered), UpdateKind::InPlace);
}

#[test]
fn close_flows_is_edge_triggered_per_luid() {
    let old = three();
    // Structural update (a channel added) with one existing channel newly capped: only that one closes.
    let structural = [old[0], capped(old[1]), old[2], spec(4, true, false)];
    assert_eq!(classify_update(&old, &structural), UpdateKind::Structural);
    assert_eq!(closing_luids(&old, &structural), vec![2000]);
    // Repeated `true`, also across a structural rebuild: closes nothing more.
    assert!(closing_luids(&structural, &structural).is_empty());
    let rebuilt = [old[0], capped(old[1])];
    assert!(closing_luids(&structural, &rebuilt).is_empty());
    // `true -> false` closes nothing.
    assert!(closing_luids(&rebuilt, &[old[0], old[1]]).is_empty());
    // Removed, then re-added with `true`: no previous spec, so it closes.
    let without = [old[0], old[2]];
    let readded = [old[0], capped(old[1]), old[2]];
    assert!(closing_luids(&rebuilt, &without).is_empty());
    assert_eq!(closing_luids(&without, &readded), vec![2000]);
    // At start there is no previous set.
    assert_eq!(closing_luids(&[], &readded), vec![2000]);
}
