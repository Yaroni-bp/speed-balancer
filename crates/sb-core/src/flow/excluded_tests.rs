use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Instant;

use super::*;
use crate::exclusions::key;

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

/// Capped per helper-pipe.md: `closeFlows: true` requires `healthy: false`.
fn capped(n: u32, weight: u32, is_default: bool) -> ChannelSpec {
    ChannelSpec {
        close_flows: true,
        ..spec(n, weight, false, is_default)
    }
}

fn app(n: u32) -> ExclusionKey {
    key(&format!(r"C:\Games\game{n}.exe")).unwrap()
}

fn remote(last: u8) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, last)), 443)
}

/// Max speed over `specs` with apps 1..=n excluded.
fn excluding(specs: &[ChannelSpec], n: u32) -> Assigner {
    let mut a = Assigner::new(Balancing::MaxSpeed);
    a.set_channels(specs);
    a.set_exclusions((1..=n).map(app).collect());
    a
}

fn three_with_default_2() -> [ChannelSpec; 3] {
    [
        spec(1, 300, true, false),
        spec(2, 100, true, true),
        spec(3, 200, true, false),
    ]
}

#[test]
fn excluded_app_stays_on_the_eligible_default_channel() {
    let mut a = excluding(&three_with_default_2(), 1);
    let now = Instant::now();
    for i in 0..20 {
        assert_eq!(a.assign_for(remote(i), Some(&app(1)), now), Some(2));
    }
}

#[test]
fn a_key_not_in_the_set_or_an_unknown_owner_follows_the_normal_rule() {
    let now = Instant::now();
    let mut a = excluding(&three_with_default_2(), 1);
    let mut normal = excluding(&three_with_default_2(), 0);
    for i in 0..12 {
        let expected = normal.assign(remote(i), now);
        let other = if i % 2 == 0 { Some(app(9)) } else { None };
        assert_eq!(a.assign_for(remote(i), other.as_ref(), now), expected);
    }
}

#[test]
fn default_capped_or_unhealthy_picks_the_fastest_and_keeps_it_until_it_fails() {
    let mut a = excluding(
        &[
            spec(1, 300, true, false),
            capped(2, 900, true),
            spec(3, 200, true, false),
        ],
        1,
    );
    assert_eq!(
        a.assign_excluded(&app(1)),
        Some(1),
        "capped default not chosen"
    );
    // Channel 3 is now faster and the default recovered: the app keeps channel 1.
    a.set_channels(&[
        spec(1, 300, true, false),
        spec(2, 900, true, true),
        spec(3, 800, true, false),
    ]);
    assert_eq!(a.assign_excluded(&app(1)), Some(1));
    // Channel 1 fails: back to the default.
    a.set_channels(&[
        spec(1, 300, false, false),
        spec(2, 900, true, true),
        spec(3, 800, true, false),
    ]);
    assert_eq!(a.assign_excluded(&app(1)), Some(2));
}

#[test]
fn a_removed_sticky_channel_is_re_picked() {
    let mut a = excluding(
        &[
            spec(1, 300, true, false),
            spec(2, 900, false, true),
            spec(3, 200, true, false),
        ],
        1,
    );
    assert_eq!(a.assign_excluded(&app(1)), Some(1));
    a.set_channels(&[spec(2, 900, false, true), spec(3, 200, true, false)]);
    assert_eq!(a.assign_excluded(&app(1)), Some(3));
}

#[test]
fn a_closed_sticky_channel_is_forgotten() {
    let mut a = excluding(
        &[
            spec(1, 300, true, false),
            spec(2, 900, false, true),
            spec(3, 200, true, false),
        ],
        1,
    );
    assert_eq!(a.assign_excluded(&app(1)), Some(1));
    a.forget(1000);
    assert!(a.excluded_sticky.is_empty());
}

#[test]
fn nothing_eligible_gives_none_and_the_paused_pass_through() {
    let specs = [capped(1, 300, false), spec(2, 100, false, true)];
    let mut a = excluding(&specs, 1);
    assert_eq!(a.assign_excluded(&app(1)), None);
    assert_eq!(a.state(), HelperState::Paused);
    let now = Instant::now();
    assert_eq!(a.assign_for(remote(1), Some(&app(1)), now), Some(2));
}

#[test]
fn replacing_the_set_changes_new_flows_only_and_drops_old_sticky_entries() {
    let specs = [
        spec(1, 300, true, false),
        spec(2, 100, false, true),
        spec(3, 200, true, false),
    ];
    let mut a = excluding(&specs, 1);
    assert_eq!(a.assign_excluded(&app(1)), Some(1));
    a.set_exclusions(vec![app(2)]);
    assert!(!a.excludes(&app(1)));
    assert!(a.excluded_sticky.is_empty(), "old app's entry dropped");
    let mut normal = excluding(&specs, 0);
    let now = Instant::now();
    assert_eq!(
        a.assign_for(remote(7), Some(&app(1)), now),
        normal.assign(remote(7), now)
    );
    assert_eq!(a.assign_for(remote(8), Some(&app(2)), now), Some(1));
}

#[test]
fn at_most_200_sticky_entries() {
    let specs = [spec(1, 300, true, false), spec(2, 100, false, true)];
    let mut a = excluding(&specs, 201);
    for n in 1..=201 {
        assert_eq!(a.assign_excluded(&app(n)), Some(1));
    }
    assert_eq!(a.excluded_sticky.len(), MAX_EXCLUDED_STICKY);
    assert!(!a.excluded_sticky.contains_key(&app(201)));
}
