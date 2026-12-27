//! T054 (L04, FR-057..FR-060; SEC-AC R43) with testkit and a pinned fake clock: the ledger feeds
//! the caps, a reached cap stops HTTP ranges, SOCKS tunnels and helper flows, caps.json survives.
#![cfg(feature = "testkit")]

mod http_support;

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use http_support::{LONG, MIB, data, probe_req, sha, wait_state, wait_until};
use sb_core::api::{
    AddSource, Channel, ChannelCapReq, ChannelHealth, ChannelId, ChannelIdReq, ChannelRole,
    ChannelSelectReq, DataCap, DataCapSetting, DownloadAddReq, DownloadState, ErrorCode,
    SessionMode, SessionStartReq, SessionState, WaitReason,
};
use sb_core::ipc::{ChannelBytes, ChannelSpec};
use sb_core::schedule::{LocalDate, LocalDateTime};
use sb_engine::Engine;
use sb_engine::ledger::Ledger;
use sb_engine::net::Dialer;
use sb_engine::socks::{SocksConfig, SocksServer, TunnelPolicy, Tunnels, USERNAME};
use sb_engine::testkit::{TempDir, Testkit, fast_timing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

const WAIT: Duration = Duration::from_secs(10);
const SEC: Duration = Duration::from_secs(1);
/// Smallest cap the contract allows.
const MIN_CAP: u64 = 10_000_000;
const SLOW_BPS: u64 = 256 * 1024;
const TODAY: LocalDate = LocalDate {
    year: 2026,
    month: 12,
    day: 6,
};
/// Overshoot the AC allows past a cap (chunks already in flight).
const OVERSHOOT: u64 = 10_000_000;

fn midnight(date: LocalDate) -> i64 {
    LocalDateTime::on(date, 0).as_utc_ms()
}

/// Testkit with the clock pinned to noon of `TODAY` (UTC offset 0).
async fn kit(channels: u8) -> Testkit {
    let kit = Testkit::start(channels).await.unwrap();
    kit.clock
        .set_now(LocalDateTime::on(TODAY, 12 * 60).as_utc_ms());
    kit
}

async fn launch(kit: &Testkit) -> Arc<Engine> {
    let config = kit.config().with_timing(fast_timing());
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    engine.recover_at_launch().await;
    engine.start();
    let n = kit.channel_ids().len();
    wait_until(WAIT, || {
        let ch = engine.channels();
        ch.len() == n && ch.iter().all(|c| c.health == ChannelHealth::Ok)
    })
    .await;
    engine
}

async fn set_cap(engine: &Engine, id: &ChannelId, cap_bytes: u64) -> Channel {
    let req = ChannelCapReq {
        id: id.clone(),
        cap: Some(DataCapSetting {
            cap_bytes,
            reset_day: 1,
        }),
    };
    engine.channel_set_cap(req).await.unwrap()
}

async fn reset(engine: &Engine, id: &ChannelId) -> Channel {
    let req = ChannelIdReq { id: id.clone() };
    engine.channel_cap_reset(req).await.unwrap()
}

fn channel(engine: &Engine, id: &str) -> Channel {
    engine.channels().into_iter().find(|c| c.id == id).unwrap()
}

fn cap(engine: &Engine, id: &str) -> DataCap {
    channel(engine, id).cap.expect("cap is set")
}

/// The ledger crosses the channel's cap (stands in for traffic of any source).
async fn exhaust(engine: &Engine, id: &ChannelId, cap_bytes: u64) {
    engine.testkit_ledger_record(id, cap_bytes, 0);
    engine.testkit_caps_tick().await;
    assert!(cap(engine, id).reached);
}

async fn add_all(
    engine: &Arc<Engine>,
    kit: &Testkit,
    save: &Path,
    channel_ids: Vec<ChannelId>,
) -> String {
    let url = kit.server.file_url().to_string();
    let token = engine.link_probe(probe_req(url)).await.unwrap().token;
    let req = DownloadAddReq {
        source: AddSource::Http {
            token,
            mirrors: None,
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids,
    };
    engine.download_add(req).await.unwrap().id
}

fn write(kit: &Testkit, name: &str, bytes: &[u8]) {
    std::fs::write(kit.data_dir.path().join(name), bytes).unwrap();
}

fn read(kit: &Testkit, name: &str) -> Option<Vec<u8>> {
    std::fs::read(kit.data_dir.path().join(name)).ok()
}

fn caps_json(records: &[(&ChannelId, u64)]) -> Vec<u8> {
    let start = sb_core::caps::period_start(1, TODAY);
    let date = format!("{:04}-{:02}-{:02}", start.year, start.month, start.day);
    let channels: serde_json::Map<String, serde_json::Value> = records
        .iter()
        .map(|(id, used)| {
            let rec = serde_json::json!({ "usedBytes": used, "periodStart": date });
            ((*id).clone(), rec)
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "version": 1, "channels": channels })).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_capped_channel_hands_its_ranges_over_and_stops_near_the_cap() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    let cap_bytes = 16 * MIB as u64;
    set_cap(&engine, &ids[1], cap_bytes).await;
    let before = engine.testkit_ledger_total(&ids[1]);
    let source = data(64 * MIB);
    kit.server.set_file(source.clone());
    let save = TempDir::new("caps-handover");
    let item = add_all(&engine, &kit, save.path(), ids.clone()).await;
    let done = wait_state(&kit, &item, DownloadState::Completed, LONG).await;
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );

    let on_b = engine.testkit_ledger_total(&ids[1]) - before;
    assert!(on_b <= cap_bytes + OVERSHOOT, "B carried {on_b}");
    engine.testkit_caps_tick().await;
    let b = cap(&engine, &ids[1]);
    assert!(b.reached, "{b:?}");
    assert_eq!(b.used_bytes, on_b);
    assert_eq!(b.resets_at, midnight(sb_core::caps::next_reset(1, TODAY)));
    assert_eq!(
        b.period_start_at,
        midnight(sb_core::caps::period_start(1, TODAY))
    );
    // New torrent peers go to the other channel.
    assert_eq!(
        engine.testkit_pick_peer_channel(false),
        Some(ids[0].clone())
    );
    assert_eq!(engine.testkit_pick_peer_channel(true), Some(ids[0].clone()));
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usage_counts_only_from_turning_the_cap_on_or_resetting_it() {
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    let engine = launch(&kit).await;
    engine.testkit_ledger_record(&id, 5_000_000, 0);
    set_cap(&engine, &id, MIN_CAP).await;
    assert_eq!(cap(&engine, &id).used_bytes, 0);
    engine.testkit_ledger_record(&id, 700, 300);
    engine.testkit_caps_tick().await;
    assert_eq!(cap(&engine, &id).used_bytes, 1_000);

    exhaust(&engine, &id, MIN_CAP).await;
    let after = reset(&engine, &id).await.cap.unwrap();
    assert_eq!((after.used_bytes, after.reached), (0, false));
    engine.testkit_ledger_record(&id, 0, 42);
    engine.testkit_caps_tick().await;
    assert_eq!(cap(&engine, &id).used_bytes, 42);

    let off = ChannelIdReq { id: id.clone() };
    let req = ChannelCapReq {
        id: id.clone(),
        cap: None,
    };
    engine.channel_set_cap(req).await.unwrap();
    let err = engine.channel_cap_reset(off).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidState);
    engine.shutdown();
}

/// SEC-AC: concurrent records from many tasks lose nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eight_tasks_of_ten_thousand_records_add_up_exactly() {
    const TASKS: u64 = 8;
    const RECORDS: u64 = 10_000;
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    let engine = launch(&kit).await;
    set_cap(&engine, &id, 100_000_000_000_000).await;
    let tasks: Vec<_> = (0..TASKS)
        .map(|_| {
            let (engine, id) = (engine.clone(), id.clone());
            tokio::spawn(async move {
                for _ in 0..RECORDS {
                    engine.testkit_ledger_record(&id, 2, 1);
                    tokio::task::yield_now().await;
                }
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    engine.testkit_caps_tick().await;
    assert_eq!(cap(&engine, &id).used_bytes, TASKS * RECORDS * 3);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_channel_capped_holds_the_item_until_reset_now() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    let source = data(8 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(SLOW_BPS));
    let save = TempDir::new("caps-wait");
    let item = add_all(&engine, &kit, save.path(), ids.clone()).await;
    wait_state(&kit, &item, DownloadState::Downloading, WAIT).await;
    for id in &ids {
        set_cap(&engine, id, MIN_CAP).await;
        exhaust(&engine, id, MIN_CAP).await;
    }
    let waiting = wait_state(&kit, &item, DownloadState::Waiting, WAIT).await;
    assert_eq!(waiting.wait_reason, Some(WaitReason::DataCap));
    assert!(engine.session().active_channel_ids.is_empty());

    kit.server.set_throttle(None);
    reset(&engine, &ids[0]).await;
    let done = wait_state(&kit, &item, DownloadState::Completed, LONG).await;
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );
    engine.shutdown();
}

async fn system_wide(engine: &Engine) {
    engine.session_stop().await.unwrap();
    let req = SessionStartReq {
        mode: SessionMode::SystemWide,
        confirm_vpn: false,
    };
    engine.session_start(req).await.unwrap();
}

fn bytes(luid: u64, rx: u64, tx: u64) -> ChannelBytes {
    ChannelBytes { luid, rx, tx }
}

/// Testkit LUIDs are the channel numbers 1..=N.
fn luid(index: usize) -> u64 {
    index as u64 + 1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn helper_bytes_count_by_delta_only_for_sent_luids_while_the_session_runs() {
    let kit = kit(2).await;
    let id = kit.channel_ids()[0].clone();
    let engine = launch(&kit).await;
    system_wide(&engine).await;
    set_cap(&engine, &id, MIN_CAP).await;
    let used = |engine: &Engine| cap(engine, &id).used_bytes;

    kit.system
        .set_channel_bytes(vec![bytes(luid(0), 1_000, 500), bytes(99, 1 << 40, 0)]);
    engine.testkit_caps_tick().await;
    assert_eq!(used(&engine), 1_500, "unknown LUID ignored");
    kit.system.set_channel_bytes(vec![bytes(luid(0), 400, 0)]);
    engine.testkit_caps_tick().await;
    assert_eq!(used(&engine), 1_500, "a decrease is a re-add, delta 0");
    kit.system.set_channel_bytes(vec![bytes(luid(0), 600, 100)]);
    engine.testkit_caps_tick().await;
    assert_eq!(used(&engine), 1_800);

    engine.session_stop().await.unwrap();
    kit.system
        .set_channel_bytes(vec![bytes(luid(0), 1 << 30, 1 << 30)]);
    engine.testkit_caps_tick().await;
    assert_eq!(used(&engine), 1_800, "no session, slot ignored");
    engine.shutdown();
}

/// Index of the first update whose flags for `luid` differ from `start` (weights ignored).
fn first_change(updates: &[Vec<ChannelSpec>], start: &[ChannelSpec], luid: u64) -> usize {
    let spec = |set: &[ChannelSpec]| {
        let s = set.iter().find(|s| s.luid == luid)?;
        Some((s.healthy, s.close_flows))
    };
    let initial = spec(start);
    updates
        .iter()
        .position(|u| spec(u) != initial)
        .expect("the channel changed")
}

/// M1: a LUID with a cap never leaves the helper set unless the set before had it closing.
fn assert_capped_leave_closed(updates: &[Vec<ChannelSpec>], capped: &BTreeSet<u64>) {
    for pair in updates.windows(2) {
        for spec in &pair[0] {
            let leaves = !pair[1].iter().any(|s| s.luid == spec.luid);
            if leaves && capped.contains(&spec.luid) {
                assert!(spec.close_flows, "left without closeFlows: {pair:?}");
            }
        }
    }
}

/// Ten one-second rate samples on the first two channels (drift → weight resends).
async fn resend_weights(engine: &Engine, ids: &[ChannelId]) {
    let base = Instant::now();
    for sec in 1..=10 {
        let step = [
            (ids[0].clone(), 4 * MIB as u64),
            (ids[1].clone(), MIB as u64),
        ];
        engine.testkit_weights_step(&step, base + SEC * sec).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn system_wide_closes_capped_flows_in_one_update_and_pauses_when_all_are_capped() {
    let kit = kit(3).await;
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    system_wide(&engine).await;
    let start = kit.system.starts()[0].channels.clone();
    set_cap(&engine, &ids[2], MIN_CAP).await;
    kit.system
        .set_channel_bytes(vec![bytes(luid(2), MIN_CAP, 0)]);
    engine.testkit_caps_tick().await;
    let closed = |u: &Vec<ChannelSpec>| u.iter().any(|s| s.luid == luid(2) && s.close_flows);
    wait_until(WAIT, || kit.system.updates().iter().any(closed)).await;
    let updates = kit.system.updates();
    let edge = &updates[first_change(&updates, &start, luid(2))];
    let c = edge.iter().find(|s| s.luid == luid(2)).unwrap();
    assert!(
        c.close_flows && !c.healthy,
        "one update carries both: {edge:?}"
    );
    assert_eq!(engine.session().state, SessionState::Active);

    resend_weights(&engine, &ids).await;
    let resent = kit.system.updates();
    assert!(resent.len() > updates.len(), "weights were resent");
    assert!(
        resent[updates.len()..].iter().all(closed),
        "a resend reopened C"
    );

    let deselect = ChannelSelectReq {
        id: ids[2].clone(),
        selected: false,
    };
    engine.select_channel(deselect).await.unwrap();
    for id in &ids[..2] {
        set_cap(&engine, id, MIN_CAP).await;
        exhaust(&engine, id, MIN_CAP).await;
    }
    wait_until(WAIT, || engine.session().state == SessionState::Paused).await;
    let all: BTreeSet<u64> = (0..3).map(luid).collect();
    assert_capped_leave_closed(&kit.system.updates(), &all);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caps_json_is_written_on_save_and_quit_and_a_restart_keeps_usage() {
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    let engine = launch(&kit).await;
    set_cap(&engine, &id, MIN_CAP).await;
    engine.testkit_ledger_record(&id, 1_234, 0);
    engine.testkit_caps_tick().await;
    engine.testkit_caps_save().await;
    let saved: serde_json::Value =
        serde_json::from_slice(&read(&kit, "caps.json").unwrap()).unwrap();
    assert_eq!(saved["channels"][&id]["usedBytes"], 1_234);

    engine.testkit_ledger_record(&id, 0, 100);
    engine.shutdown_flushed().await;
    let again = launch(&kit).await;
    wait_until(WAIT, || {
        channel(&again, &id)
            .cap
            .is_some_and(|c| c.used_bytes == 1_334)
    })
    .await;
    again.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quarantined_channels_json_turns_stored_caps_invalid_until_reset_or_set() {
    let kit = kit(3).await;
    let ids = kit.channel_ids();
    write(&kit, "channels.json", b"{ not json");
    write(
        &kit,
        "caps.json",
        &caps_json(&[(&ids[0], 5), (&ids[1], 5_000_000)]),
    );
    let engine = launch(&kit).await;
    assert!(read(&kit, "channels.json.corrupt").is_some());
    for id in &ids[..2] {
        let ch = channel(&engine, id);
        assert!(ch.cap_invalid && ch.cap.is_none(), "{ch:?}");
    }
    assert_eq!(engine.session().active_channel_ids, vec![ids[2].clone()]);
    assert_eq!(
        engine.testkit_pick_peer_channel(false),
        Some(ids[2].clone())
    );

    let off = reset(&engine, &ids[0]).await;
    assert!(!off.cap_invalid && off.cap.is_none());
    let set = set_cap(&engine, &ids[1], MIN_CAP).await;
    assert!(!set.cap_invalid);
    assert_eq!(
        set.cap.map(|c| (c.used_bytes, c.reached)),
        Some((5_000_000, false))
    );
    let stored: serde_json::Value =
        serde_json::from_slice(&read(&kit, "caps.json").unwrap()).unwrap();
    assert!(
        stored["channels"].get(&ids[0]).is_none(),
        "no counter after Off"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_typed_field_keeps_the_rest_and_a_set_cap_without_counter_is_reached() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let prefs = serde_json::json!({ "version": 1, "channels": {
        &ids[0]: { "selected": true, "colorIndex": 0, "limitBps": "fast", "role": 42,
                   "cap": { "capBytes": 20_000_000, "resetDay": 1 } },
        &ids[1]: { "selected": true, "colorIndex": 1, "role": "backup",
                   "cap": { "capBytes": 20_000_000, "resetDay": 1 } },
    }});
    write(&kit, "channels.json", &serde_json::to_vec(&prefs).unwrap());
    write(&kit, "caps.json", &caps_json(&[(&ids[0], 1_234)]));
    let engine = launch(&kit).await;
    assert!(read(&kit, "channels.json.corrupt").is_none());
    engine.testkit_caps_tick().await;
    let a = channel(&engine, &ids[0]);
    assert_eq!(
        (a.limit_bps, a.role, a.selected),
        (None, ChannelRole::Main, true)
    );
    assert_eq!(
        a.cap.map(|c| (c.cap_bytes, c.used_bytes)),
        Some((20_000_000, 1_234))
    );
    let b = channel(&engine, &ids[1]);
    assert_eq!(b.role, ChannelRole::Backup);
    assert!(
        b.cap.is_some_and(|c| c.reached),
        "unknown counter fails closed: {b:?}"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_channels_and_caps_files_stay_byte_identical() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let huge = vec![b' '; 4 * MIB + 1];
    write(&kit, "channels.json", &huge);
    write(&kit, "caps.json", &huge);
    let engine = launch(&kit).await;
    let deselect = ChannelSelectReq {
        id: ids[1].clone(),
        selected: false,
    };
    engine.select_channel(deselect).await.unwrap();
    set_cap(&engine, &ids[0], MIN_CAP).await;
    engine.testkit_ledger_record(&ids[0], 10, 0);
    engine.testkit_caps_tick().await;
    engine.testkit_caps_save().await;
    engine.shutdown_flushed().await;
    for name in ["channels.json", "caps.json"] {
        assert!(
            read(&kit, name) == Some(huge.clone()),
            "{name} was rewritten"
        );
        assert!(
            read(&kit, &format!("{name}.corrupt")).is_none(),
            "{name} moved"
        );
    }
}

/// Always picks one channel; no own addresses.
struct OneChannel(ChannelId);

impl TunnelPolicy for OneChannel {
    fn pick(&self, _open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        Some(self.0.clone())
    }

    fn is_own_address(&self, _ip: IpAddr) -> bool {
        false
    }
}

/// A non-loopback address of this host (a UDP connect sends no packet).
async fn host_ip() -> IpAddr {
    let udp = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    udp.connect("192.0.2.1:9").await.unwrap();
    udp.local_addr().unwrap().ip()
}

async fn echo_server(ip: IpAddr) -> SocketAddr {
    let listener = TcpListener::bind(SocketAddr::new(ip, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut rx, mut tx) = stream.split();
                let _ = tokio::io::copy(&mut rx, &mut tx).await;
            });
        }
    });
    addr
}

/// Authenticated CONNECT to an IPv4 `target`; panics unless the server grants it.
async fn connect(server: &SocksServer, target: SocketAddr) -> TcpStream {
    let IpAddr::V4(ip) = target.ip() else {
        panic!("host IP is IPv4 in the test container")
    };
    let mut stream = TcpStream::connect(server.addr()).await.unwrap();
    let mut hello = vec![5, 1, 2, 1, USERNAME.len() as u8];
    hello.extend(USERNAME.as_bytes());
    hello.push(server.password().len() as u8);
    hello.extend(server.password().as_bytes());
    hello.extend([5, 1, 0, 1]);
    hello.extend(ip.octets());
    hello.extend(target.port().to_be_bytes());
    stream.write_all(&hello).await.unwrap();
    let mut reply = [0u8; 2 + 2 + 10];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply[..5], &[5, 2, 1, 0, 5], "auth ok");
    assert_eq!(reply[5], 0, "connect granted");
    stream
}

/// Seeding upload (client → remote) counts, and a channel at its cap closes the tunnel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tunnel_upload_counts_and_a_capped_channel_closes_its_tunnels() {
    let kit = kit(2).await;
    let id = kit.channel_ids()[1].clone();
    let ledger = Ledger::default();
    let config = SocksConfig {
        dialer: Dialer::new(kit.net.clone()),
        policy: Arc::new(OneChannel(id.clone())),
        tunnels: Arc::new(Tunnels::with_ledger(ledger.clone())),
    };
    let server = SocksServer::start(config).await.unwrap();
    let echo = echo_server(host_ip().await).await;
    let mut stream = connect(&server, echo).await;
    let payload = vec![0x5a_u8; 10_000];
    stream.write_all(&payload).await.unwrap();
    let mut back = vec![0u8; payload.len()];
    stream.read_exact(&mut back).await.unwrap();
    wait_until(WAIT, || ledger.rx_tx(&id) == (10_000, 10_000)).await;

    ledger.set_stops(&HashMap::from([(id.clone(), ledger.total(&id))]));
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(WAIT, stream.read(&mut byte)).await;
    assert!(
        matches!(read, Ok(Ok(0) | Err(_))),
        "tunnel still open: {read:?}"
    );
}
