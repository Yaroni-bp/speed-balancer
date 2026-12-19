use std::net::Ipv4Addr;

use serde_json::json;

use super::*;

const TUN: u64 = 123_456_789;
const NIC: u64 = 987_654_321;

fn snapshot_json() -> serde_json::Value {
    json!({
        "version": 1, "createdAt": 1_764_921_600_000_i64, "helperPid": 4242,
        "tun": { "guid": TUN_GUID, "luid": TUN },
        "routes": [ { "prefix": "0.0.0.0/1", "luid": TUN }, { "prefix": "128.0.0.0/1", "luid": TUN } ],
        "ifSettings": [ { "luid": NIC, "family": "ipv4", "weakHostSend": true, "forwarding": true } ]
    })
}

fn snapshot() -> Snapshot {
    Snapshot::parse(snapshot_json().to_string().as_bytes()).unwrap()
}

fn route(dest: [u8; 4], luid: u64) -> LiveRoute {
    LiveRoute {
        dest: Ipv4Addr::from(dest).into(),
        prefix_len: 1,
        luid,
    }
}

fn setting(luid: u64, weak_host_send: bool, forwarding: bool) -> IfSetting {
    IfSetting {
        luid,
        family: IpFamily::Ipv4,
        weak_host_send,
        forwarding,
    }
}

/// Everything the helper did is still in place.
fn live_after_crash() -> LiveNet {
    LiveNet {
        tun_luid: Some(TUN),
        routes: vec![route([0, 0, 0, 0], TUN), route([128, 0, 0, 0], TUN)],
        if_settings: vec![setting(NIC, false, false)],
        physical_luids: vec![NIC],
        tun_ula: false,
    }
}

#[test]
fn full_plan_in_order() {
    let plan = restore_plan(&snapshot(), &live_after_crash());
    let expected = vec![
        RestoreStep::DeleteRoute {
            prefix: CapturePrefix::Low,
            luid: TUN,
        },
        RestoreStep::DeleteRoute {
            prefix: CapturePrefix::High,
            luid: TUN,
        },
        RestoreStep::RemoveTun { luid: TUN },
        // Forwarding was on too, but it is never turned back on.
        RestoreStep::RevertIfSetting {
            luid: NIC,
            family: IpFamily::Ipv4,
        },
    ];
    assert_eq!(plan, expected);
    let found = leftovers(&snapshot(), &live_after_crash());
    assert!(found.tun && found.routes == 2 && found.if_settings == 1);
}

#[test]
fn foreign_prefix_and_foreign_luid_routes_are_ignored() {
    let mut snap = snapshot();
    snap.routes = vec![
        RouteRecord {
            prefix: "0.0.0.0/0".into(),
            luid: TUN,
        },
        RouteRecord {
            prefix: "10.0.0.0/8".into(),
            luid: TUN,
        },
        RouteRecord {
            prefix: " 0.0.0.0/1".into(),
            luid: TUN,
        },
        RouteRecord {
            prefix: "128.0.0.0/1".into(),
            luid: NIC,
        },
    ];
    let mut live = live_after_crash();
    live.routes.push(LiveRoute {
        dest: Ipv4Addr::UNSPECIFIED.into(),
        prefix_len: 0,
        luid: TUN,
    });
    live.routes.push(route([128, 0, 0, 0], NIC));
    let plan = restore_plan(&snap, &live);
    assert!(
        plan.iter()
            .all(|s| !matches!(s, RestoreStep::DeleteRoute { .. })),
        "{plan:?}"
    );
}

/// No route is deleted, and the only adapter step targets the live fixed-GUID TUN.
fn assert_only_live_tun_touched(plan: &[RestoreStep]) {
    assert!(
        plan.iter().all(|s| match s {
            RestoreStep::DeleteRoute { .. } | RestoreStep::RemoveUla { .. } => false,
            RestoreStep::RemoveTun { luid } => *luid == TUN,
            RestoreStep::RevertIfSetting { .. } => true,
        }),
        "{plan:?}"
    );
    assert!(plan.contains(&RestoreStep::RemoveTun { luid: TUN }));
}

#[test]
fn foreign_guid_or_tun_luid_touches_no_foreign_adapter_or_route() {
    let mut snap = snapshot();
    snap.tun.guid = "{00000000-0000-0000-0000-000000000001}".into();
    assert_only_live_tun_touched(&restore_plan(&snap, &live_after_crash()));
    // A snapshot that claims a real adapter's LUID as the TUN never matches the live TUN.
    let mut snap = snapshot();
    snap.tun.luid = NIC;
    snap.routes = vec![RouteRecord {
        prefix: "0.0.0.0/1".into(),
        luid: NIC,
    }];
    let mut live = live_after_crash();
    live.routes.push(route([0, 0, 0, 0], NIC));
    assert_only_live_tun_touched(&restore_plan(&snap, &live));
}

#[test]
fn tun_present_before_its_luid_was_recorded_is_still_removed() {
    let mut snap = snapshot();
    snap.tun.luid = 0;
    snap.routes.clear();
    let found = leftovers(&snap, &live_after_crash());
    assert!(found.tun && found.routes == 0);
    assert!(
        restore_plan(&snap, &live_after_crash()).contains(&RestoreStep::RemoveTun { luid: TUN })
    );
}

#[test]
fn tun_guid_match_ignores_case_and_braces() {
    assert!(is_tun_guid(&TUN_GUID.to_ascii_lowercase()));
    assert!(is_tun_guid(TUN_GUID.trim_matches(|c| c == '{' || c == '}')));
    assert!(!is_tun_guid("{6C2B1E0A-5F3D-4A8E-9B27-3D41C8E5A9F1}"));
}

#[test]
fn if_settings_revert_only_what_the_helper_still_holds() {
    let mut snap = snapshot();
    snap.if_settings = vec![
        setting(1, true, false),  // weakHostSend was on, still off -> revert it
        setting(2, false, false), // helper changed nothing
        setting(3, true, true),   // user already turned both back on
        setting(4, true, true),   // adapter gone
        setting(1, false, true),  // duplicate entry, ignored
    ];
    let mut live = live_after_crash();
    live.if_settings = vec![
        setting(1, false, false),
        setting(2, true, true),
        setting(3, true, true),
    ];
    live.physical_luids = vec![1, 2, 3, 4];
    let expected = RestoreStep::RevertIfSetting {
        luid: 1,
        family: IpFamily::Ipv4,
    };
    assert_eq!(reverts(&snap, &live), vec![expected]);
}

fn reverts(snap: &Snapshot, live: &LiveNet) -> Vec<RestoreStep> {
    restore_plan(snap, live)
        .into_iter()
        .filter(|s| matches!(s, RestoreStep::RevertIfSetting { .. }))
        .collect()
}

#[test]
fn forwarding_is_never_turned_back_on() {
    let mut snap = snapshot();
    snap.if_settings = vec![setting(NIC, false, true)];
    assert!(reverts(&snap, &live_after_crash()).is_empty());
    assert_eq!(leftovers(&snap, &live_after_crash()).if_settings, 0);
}

#[test]
fn if_settings_on_non_physical_adapters_are_ignored() {
    let mut live = live_after_crash();
    // A snapshot naming the TUN, a VPN or any adapter that is not a present physical one.
    live.physical_luids = vec![42];
    live.if_settings.push(setting(TUN, false, false));
    let mut snap = snapshot();
    snap.if_settings.push(setting(TUN, true, true));
    assert!(reverts(&snap, &live).is_empty());
}

#[test]
fn clean_system_has_no_leftovers() {
    let live = LiveNet {
        if_settings: vec![setting(NIC, true, true)],
        ..LiveNet::default()
    };
    assert!(restore_plan(&snapshot(), &live).is_empty());
    assert!(leftovers(&snapshot(), &live).is_empty());
}

#[test]
fn parse_rejects_oversize_wrong_version_and_unknown_fields() {
    let big = vec![b' '; MAX_SNAPSHOT_BYTES + 1];
    assert_eq!(Snapshot::parse(&big), Err(SnapshotError::TooLarge));
    let mut v2 = snapshot_json();
    v2["version"] = json!(2);
    assert_eq!(
        Snapshot::parse(v2.to_string().as_bytes()),
        Err(SnapshotError::Version)
    );
    let mut extra = snapshot_json();
    extra["exec"] = json!("cmd.exe");
    assert_eq!(
        Snapshot::parse(extra.to_string().as_bytes()),
        Err(SnapshotError::Malformed)
    );
    let round = Snapshot::parse(&snapshot().encode().unwrap()).unwrap();
    assert_eq!(round, snapshot());
}

mod ipv6 {
    use std::net::{IpAddr, Ipv6Addr};

    use super::*;

    fn record(prefix: &str, luid: u64) -> RouteRecord {
        RouteRecord {
            prefix: prefix.into(),
            luid,
        }
    }

    fn route6(dest: &str, prefix_len: u8, luid: u64) -> LiveRoute {
        LiveRoute {
            dest: IpAddr::V6(dest.parse::<Ipv6Addr>().unwrap()),
            prefix_len,
            luid,
        }
    }

    /// A session snapshot with all four routes (contract example).
    fn snapshot4() -> Snapshot {
        let mut snap = snapshot();
        snap.routes
            .extend([record("::/1", TUN), record("8000::/1", TUN)]);
        snap
    }

    /// Crash with IPv4 + IPv6 capture and the ULA still in place.
    fn live4() -> LiveNet {
        let mut live = live_after_crash();
        live.routes
            .extend([route6("::", 1, TUN), route6("8000::", 1, TUN)]);
        live.tun_ula = true;
        live
    }

    fn deleted(plan: &[RestoreStep]) -> Vec<CapturePrefix> {
        plan.iter()
            .filter_map(|s| match s {
                RestoreStep::DeleteRoute { prefix, luid } if *luid == TUN => Some(*prefix),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn four_routes_then_ula_then_tun_then_flags() {
        let plan = restore_plan(&snapshot4(), &live4());
        assert_eq!(deleted(&plan), CAPTURE_PREFIXES.to_vec());
        assert_eq!(plan.len(), 7, "{plan:?}");
        assert_eq!(plan[4], RestoreStep::RemoveUla { luid: TUN });
        assert_eq!(plan[5], RestoreStep::RemoveTun { luid: TUN });
        let found = leftovers(&snapshot4(), &live4());
        assert!(found.tun && found.ula && found.routes == 4 && found.if_settings == 1);
    }

    #[test]
    fn v1_snapshot_with_only_ipv4_routes_still_restores() {
        let plan = restore_plan(&snapshot(), &live4());
        assert_eq!(deleted(&plan), IPV4_CAPTURE.to_vec());
        assert!(plan.contains(&RestoreStep::RemoveTun { luid: TUN }));
    }

    #[test]
    fn equivalent_spellings_match_and_count_once() {
        let mut snap = snapshot();
        snap.routes = [
            "0::/1",
            "::0/1",
            "0:0:0:0:0:0:0:0/1",
            "8000:0::/1",
            "8000::0/01",
        ]
        .map(|p| record(p, TUN))
        .to_vec();
        assert_eq!(
            deleted(&restore_plan(&snap, &live4())),
            IPV6_CAPTURE.to_vec()
        );
    }

    #[test]
    fn foreign_ipv6_prefixes_luids_and_families_are_ignored() {
        let mut snap = snapshot();
        snap.routes = [
            "::/0",
            "::/2",
            "8000::/2",
            "::/128",
            " ::/1",
            "::/1 ",
            "[::]/1",
            // IPv6 prefixes that "carry" IPv4 addresses are not the IPv4 capture routes.
            "::ffff:0.0.0.0/1",
            "::ffff:128.0.0.0/1",
            "::128.0.0.0/1",
        ]
        .map(|p| record(p, TUN))
        .to_vec();
        snap.routes.push(record("::/1", NIC));
        let mut live = live4();
        live.routes.extend([
            route6("::", 0, TUN),
            route6("::ffff:0.0.0.0", 1, TUN),
            route6("::ffff:128.0.0.0", 1, TUN),
            route6("::", 1, NIC),
        ]);
        assert!(deleted(&restore_plan(&snap, &live)).is_empty());
        assert!(
            restore_plan(&snap, &live)
                .iter()
                .all(|s| !matches!(s, RestoreStep::DeleteRoute { luid, .. } if *luid == NIC))
        );
    }

    #[test]
    fn ipv6_route_must_be_live_on_the_tun_and_same_family() {
        let mut live = live4();
        // The IPv6 routes are gone; IPv4-mapped look-alikes and a `::/1` on a NIC remain.
        live.routes.retain(|r| r.dest.is_ipv4());
        live.routes
            .extend([route6("::ffff:0.0.0.0", 1, TUN), route6("::", 1, NIC)]);
        assert_eq!(
            deleted(&restore_plan(&snapshot4(), &live)),
            IPV4_CAPTURE.to_vec()
        );
        // An IPv4 route named like an IPv6 one never stands in for it.
        live.routes = vec![LiveRoute {
            dest: std::net::Ipv4Addr::UNSPECIFIED.into(),
            prefix_len: 1,
            luid: TUN,
        }];
        assert_eq!(
            deleted(&restore_plan(&snapshot4(), &live)),
            vec![CapturePrefix::Low]
        );
    }

    #[test]
    fn ula_is_removed_only_on_the_recorded_product_tun() {
        let mut foreign_luid = snapshot4();
        foreign_luid.tun.luid = NIC;
        let mut foreign_guid = snapshot4();
        foreign_guid.tun.guid = "{00000000-0000-0000-0000-000000000001}".into();
        let mut unrecorded = snapshot4();
        unrecorded.tun.luid = 0;
        for snap in [foreign_luid, foreign_guid, unrecorded] {
            let plan = restore_plan(&snap, &live4());
            assert!(
                plan.iter()
                    .all(|s| !matches!(s, RestoreStep::RemoveUla { .. })),
                "{plan:?}"
            );
        }
        let mut no_ula = live4();
        no_ula.tun_ula = false;
        assert!(!leftovers(&snapshot4(), &no_ula).ula);
    }

    #[test]
    fn parse_compares_values_not_strings() {
        assert_eq!(CapturePrefix::parse("0::/1"), Some(CapturePrefix::V6Low));
        assert_eq!(CapturePrefix::parse("::0/1"), Some(CapturePrefix::V6Low));
        assert_eq!(
            CapturePrefix::parse("8000::/1"),
            Some(CapturePrefix::V6High)
        );
        assert_eq!(CapturePrefix::parse("::ffff:0.0.0.0/1"), None);
        assert_eq!(CapturePrefix::parse("8000::/2"), None);
        for p in CAPTURE_PREFIXES {
            assert_eq!(CapturePrefix::parse(p.as_str()), Some(p));
        }
    }
}

mod ipv6_plan {
    use std::net::{IpAddr, Ipv6Addr};

    use super::super::ipv6::*;
    use super::{LiveRoute, NIC, TUN};

    fn addr(text: &str, luid: u64) -> HostAddr {
        HostAddr {
            addr: text.parse().unwrap(),
            luid,
        }
    }

    fn default_route(luid: u64) -> LiveRoute {
        LiveRoute {
            dest: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            prefix_len: 0,
            luid,
        }
    }

    #[test]
    fn ipv6_on_the_host_is_captured() {
        assert_eq!(ipv6_plan(UlaOutcome::Added, true), Ipv6Plan::Capture);
        assert_eq!(ipv6_plan(UlaOutcome::Added, false), Ipv6Plan::Capture);
    }

    /// Software loopback (ifType 24 in the LUID's top 16 bits), interface index 1.
    const LOOPBACK: u64 = (24 << 48) | (1 << 24);

    fn host(routes: &[LiveRoute], addrs: &[HostAddr], interfaces: &[u64]) -> bool {
        let tables = HostIpv6 {
            routes,
            addrs,
            interfaces,
        };
        host_has_ipv6(TUN, Some(tables))
    }

    #[test]
    fn no_ipv6_anywhere_is_skipped() {
        // Only loopback and the TUN itself have IPv6: nothing can leave the host.
        let addrs = [addr("::1", LOOPBACK), addr("fd53:4241::1", TUN)];
        let has = host(&[default_route(TUN)], &addrs, &[LOOPBACK, TUN]);
        assert!(!has);
        assert_eq!(ipv6_plan(UlaOutcome::Ipv6Unavailable, has), Ipv6Plan::Skip);
    }

    /// qa/security-T026-T027 M1 (a): SLAAC may add a global address and `::/0` seconds later.
    #[test]
    fn link_local_only_counts_as_ipv6() {
        for link_local in ["fe80::1", "febf::1"] {
            assert!(host(&[], &[addr(link_local, NIC)], &[]), "{link_local}");
        }
    }

    #[test]
    fn ipv6_interface_without_addresses_on_another_adapter_counts() {
        assert!(host(&[], &[], &[NIC]));
        assert!(!host(&[], &[], &[TUN, LOOPBACK]));
    }

    #[test]
    fn unreadable_tables_count_as_ipv6() {
        assert!(host_has_ipv6(TUN, None));
        assert_eq!(
            ipv6_plan(UlaOutcome::Ipv6Unavailable, host_has_ipv6(TUN, None)),
            Ipv6Plan::Fail
        );
    }

    #[test]
    fn ula_failure_with_ipv6_on_an_adapter_fails_closed() {
        for (routes, addrs) in [
            (vec![default_route(NIC)], vec![]),
            (vec![], vec![addr("2001:db8::5", NIC)]),
            (vec![], vec![addr("fd00::5", NIC)]),
        ] {
            let has = host(&routes, &addrs, &[]);
            assert!(has, "{routes:?} {addrs:?}");
            assert_eq!(ipv6_plan(UlaOutcome::Ipv6Unavailable, has), Ipv6Plan::Fail);
        }
        // Any other ULA failure fails even when the host has no IPv6.
        assert_eq!(ipv6_plan(UlaOutcome::Failed, false), Ipv6Plan::Fail);
        assert_eq!(ipv6_plan(UlaOutcome::Failed, true), Ipv6Plan::Fail);
    }

    #[test]
    fn only_a_v6_default_route_counts() {
        let v4_default = LiveRoute {
            dest: std::net::Ipv4Addr::UNSPECIFIED.into(),
            prefix_len: 0,
            luid: NIC,
        };
        let v6_specific = LiveRoute {
            dest: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            prefix_len: 1,
            luid: NIC,
        };
        assert!(!host(&[v4_default, v6_specific], &[], &[]));
    }

    /// M1 (b): IPv6 that shows up mid-session (an adapter plugged in, IPv6 rebound on the TUN, an
    /// unreadable TUN) must start capture; an already captured session needs nothing.
    #[test]
    fn ipv6_appearing_while_skipped_requires_capture() {
        let appeared = host(&[], &[addr("fe80::2", NIC)], &[NIC]);
        assert!(capture_required(true, Some(false), appeared));
        assert!(capture_required(true, Some(true), false));
        assert!(capture_required(true, None, false));
        assert!(capture_required(
            true,
            Some(false),
            host_has_ipv6(TUN, None)
        ));
        assert!(!capture_required(true, Some(false), false));
        assert!(!capture_required(false, None, true));
    }
}

mod liveness {
    use super::super::liveness::*;
    use super::snapshot;

    const CREATED: i64 = 1_764_921_600_000;
    const HELPER: &str = r"C:\Program Files\Speed Balancer\sb-helper.exe";

    fn running(image: &str, started_ms: i64) -> OwnerProbe {
        OwnerProbe::Running {
            image: image.to_owned(),
            started_ms,
        }
    }

    #[test]
    fn genuine_owner_is_alive() {
        assert!(owner_alive(&snapshot(), &running(HELPER, CREATED - 1_000)));
        assert!(owner_alive(&snapshot(), &running(HELPER, CREATED)));
    }

    #[test]
    fn reused_pid_of_a_newer_process_is_not_alive() {
        assert!(!owner_alive(&snapshot(), &running(HELPER, CREATED + 1)));
    }

    #[test]
    fn other_image_with_that_pid_is_not_alive() {
        let other = r"C:\Windows\System32\svchost.exe";
        assert!(!owner_alive(&snapshot(), &running(other, CREATED - 1_000)));
        let lookalike = r"C:\x\not-sb-helper.exe";
        assert!(!owner_alive(
            &snapshot(),
            &running(lookalike, CREATED - 1_000)
        ));
    }

    #[test]
    fn gone_or_denied_is_not_alive() {
        assert!(!owner_alive(&snapshot(), &OwnerProbe::Gone));
        assert!(!owner_alive(&snapshot(), &OwnerProbe::Denied));
    }

    #[test]
    fn pid_zero_is_never_alive() {
        let mut snap = snapshot();
        snap.helper_pid = 0;
        snap.created_at = i64::MAX;
        assert!(!owner_alive(&snap, &running(HELPER, 0)));
    }

    #[test]
    fn image_name_is_case_insensitive_and_path_form_agnostic() {
        assert!(is_helper_image(r"\\?\C:\APP\SB-HELPER.EXE"));
        assert!(is_helper_image("sb-helper.exe"));
        assert!(!is_helper_image(r"C:\app\sb-helper.exe.bak"));
    }

    #[test]
    fn filetime_converts_to_unix_ms() {
        // 1970-01-01 in FILETIME ticks, and one second later.
        let epoch = 116_444_736_000_000_000_u64;
        assert_eq!(filetime_to_unix_ms(epoch), 0);
        assert_eq!(filetime_to_unix_ms(epoch + 10_000_000), 1_000);
    }
}
