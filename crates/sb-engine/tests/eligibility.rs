//! T053 (FR-055, FR-056, FR-019 CR-2; SEC-AC R44) with testkit: one `Eligibility` drives the HTTP
//! planner, the peer picker, `Session` and the System-wide specs; backups only when no main qualifies.
#![cfg(feature = "testkit")]

mod http_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use http_support::{KIB, LONG, MIB, add, data, probe_req, sha, wait_state, wait_until};
use sb_core::api::{
    AddSource, ChannelHealth, ChannelId, ChannelLimitReq, ChannelRole, ChannelRoleReq,
    ChannelSegments, DownloadAddReq, DownloadState, ErrorCode, SessionMode, SessionStartReq,
    SessionState,
};
use sb_core::ipc::ChannelSpec;
use sb_engine::Engine;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{TempDir, Testkit, fast_timing};

const WAIT: Duration = Duration::from_secs(10);
const SEC: Duration = Duration::from_secs(1);
/// Per-connection server rate: a 512 KiB segment takes about two seconds.
const SLOW_BPS: u64 = 256 * 1024;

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

async fn set_role(engine: &Engine, id: &ChannelId, role: ChannelRole) {
    let req = ChannelRoleReq {
        id: id.clone(),
        role,
    };
    let channel = engine.channel_set_role(req).await.unwrap();
    assert_eq!(channel.role, role);
}

/// Bytes the server sent over channel `index` for anything but health checks.
fn payload(kit: &Testkit, index: usize) -> u64 {
    let id = &kit.channel_ids()[index];
    let ip = kit.net.source_ip(id).unwrap();
    let public = kit.ledger.public_ip(ip).unwrap();
    let trace = format!("h=testkit\nip={public}\n").len() as u64;
    let hits = kit.ledger.trace_hits(ip).len() as u64;
    let rx = kit.ledger.counters(ip).unwrap().rx_bytes;
    rx.saturating_sub(hits * trace)
}

/// The channel's segment counts of the running item.
fn segments(engine: &Engine, item: &str, channel: &str) -> Option<ChannelSegments> {
    engine.http_channel_segments(item, channel)
}

fn using_backup_flips(kit: &Testkit) -> Vec<bool> {
    let mut seen: Vec<bool> = Vec::new();
    for (_, event) in kit.sink.events() {
        if let EngineEvent::SessionChanged(s) = event
            && seen.last() != Some(&s.using_backup)
        {
            seen.push(s.using_backup);
        }
    }
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_healthy_main_keeps_the_backup_free_of_payload_and_tunnels() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[1], ChannelRole::Backup).await;
    let session = engine.session();
    assert_eq!(session.active_channel_ids, vec![ids[0].clone()]);
    assert!(!session.using_backup && !session.no_main_channel);
    assert_eq!(
        engine.testkit_pick_peer_channel(false),
        Some(ids[0].clone())
    );
    assert_eq!(engine.testkit_pick_peer_channel(true), Some(ids[0].clone()));

    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    let save = TempDir::new("elig-main");
    let hits_before = kit
        .ledger
        .trace_hits(kit.net.source_ip(&ids[1]).unwrap())
        .len();
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    let file = std::fs::read(save.path().join(&done.name)).unwrap();
    assert_eq!(sha(&file), sha(&source));
    assert_eq!(payload(&kit, 1), 0, "backup carried HTTP payload");
    assert!(payload(&kit, 0) >= 32 * MIB as u64);
    // Health checks keep running on the backup.
    let backup_ip = kit.net.source_ip(&ids[1]).unwrap();
    wait_until(WAIT, || {
        kit.ledger.trace_hits(backup_ip).len() > hits_before + 1
    })
    .await;
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backup_takes_over_when_main_drops_and_drains_when_main_returns() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[1], ChannelRole::Backup).await;
    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(SLOW_BPS));
    let save = TempDir::new("elig-switch");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || payload(&kit, 0) > 12 * MIB as u64).await;

    kit.net.set_internet(&ids[0], false);
    let dropped = Instant::now();
    wait_until(LONG, || payload(&kit, 1) > 0).await;
    assert!(
        dropped.elapsed() <= 5 * SEC,
        "backup got work after {:?}",
        dropped.elapsed()
    );
    assert!(engine.session().using_backup);
    assert_eq!(
        engine.testkit_pick_peer_channel(false),
        Some(ids[1].clone())
    );

    kit.net.set_internet(&ids[0], true);
    wait_until(WAIT, || !engine.session().using_backup).await;
    assert_eq!(
        engine.testkit_pick_peer_channel(false),
        Some(ids[0].clone())
    );
    assert_drains(&engine, &item.id, &ids).await;

    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    let file = std::fs::read(save.path().join(&done.name)).unwrap();
    assert_eq!(sha(&file), sha(&source));
    assert_eq!(using_backup_flips(&kit), vec![false, true, false]);
    engine.shutdown();
}

/// After the supervisor's next tick the backup takes nothing new: its running segments finish
/// (done grows by at most what was active, at least one is not cut) while main gets new ones.
async fn assert_drains(engine: &Engine, item: &str, ids: &[ChannelId]) {
    tokio::time::sleep(Duration::from_millis(300)).await;
    let backup = segments(engine, item, &ids[1]).unwrap();
    let main = segments(engine, item, &ids[0]).unwrap();
    assert!(backup.active > 0, "backup had running segments: {backup:?}");
    let mut last = backup.clone();
    wait_until_async_segments(engine, item, &ids[1], &mut last).await;
    assert!(
        last.done > backup.done,
        "running segments were cut: {backup:?} → {last:?}"
    );
    assert!(
        last.done <= backup.done + backup.active,
        "backup got new segments: {backup:?} → {last:?}"
    );
    let main_now = segments(engine, item, &ids[0]).unwrap();
    assert!(
        main_now.done + main_now.active > main.done,
        "main got no new segments"
    );
}

/// Polls until the backup has no running segment; `last` keeps its final counts.
async fn wait_until_async_segments(
    engine: &Engine,
    item: &str,
    channel: &str,
    last: &mut ChannelSegments,
) {
    let deadline = Instant::now() + LONG;
    while last.active > 0 {
        assert!(Instant::now() < deadline, "backup never drained: {last:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Some(now) = segments(engine, item, channel) {
            *last = now;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_eligible_starts_no_segment_and_no_tunnel_anywhere() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[1], ChannelRole::Backup).await;
    kit.net.set_internet(&ids[0], false);
    kit.net.set_internet(&ids[1], false);
    wait_until(WAIT, || engine.session().active_channel_ids.is_empty()).await;
    let session = engine.session();
    assert!(!session.using_backup && !session.no_main_channel);
    assert_eq!(engine.testkit_pick_peer_channel(false), None);
    assert_eq!(engine.testkit_pick_peer_channel(true), None);
    let probe = probe_req(kit.server.file_url().to_string());
    let err = engine.link_probe(probe).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NoChannels);
    assert_eq!(payload(&kit, 0) + payload(&kit, 1), 0);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_selected_backups_act_as_main_and_unknown_ids_are_not_found() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[0], ChannelRole::Backup).await;
    set_role(&engine, &ids[1], ChannelRole::Backup).await;
    let session = engine.session();
    assert_eq!(session.active_channel_ids, ids);
    assert!(session.no_main_channel && !session.using_backup);
    let unknown = ChannelRoleReq {
        id: "{00000000-0000-4000-8000-0000000000ff}".to_owned(),
        role: ChannelRole::Backup,
    };
    let err = engine.channel_set_role(unknown).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    engine.shutdown();
    let again = Engine::new(kit.platform(), kit.config()).await.unwrap();
    again.start();
    wait_until(WAIT, || again.channels().len() == 2).await;
    assert!(
        again
            .channels()
            .iter()
            .all(|c| c.role == ChannelRole::Backup),
        "role persisted"
    );
    again.shutdown();
}

async fn system_wide(engine: &Engine) {
    engine.session_stop().await.unwrap();
    let req = SessionStartReq {
        mode: SessionMode::SystemWide,
        confirm_vpn: false,
    };
    engine.session_start(req).await.unwrap();
}

fn healthy(specs: &[ChannelSpec]) -> Vec<bool> {
    specs.iter().map(|s| s.healthy).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn system_wide_gets_healthy_from_eligibility_and_pauses_below_two() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[1], ChannelRole::Backup).await;
    system_wide(&engine).await;
    assert_eq!(healthy(&kit.system.starts()[0].channels), vec![true, false]);
    assert_eq!(engine.session().state, SessionState::Paused);

    set_role(&engine, &ids[1], ChannelRole::Main).await;
    wait_until(WAIT, || engine.session().state == SessionState::Active).await;
    let updates = kit.system.updates();
    assert_eq!(healthy(updates.last().unwrap()), vec![true, true]);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn weight_resends_and_limit_changes_still_send_the_backup_unhealthy() {
    let kit = Testkit::start(3).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[2], ChannelRole::Backup).await;
    system_wide(&engine).await;
    assert_eq!(
        healthy(&kit.system.starts()[0].channels),
        vec![true, true, false]
    );
    assert_eq!(engine.session().state, SessionState::Active);

    let base = Instant::now();
    for sec in 1..=10 {
        let step = [
            (ids[0].clone(), 4 * MIB as u64),
            (ids[1].clone(), MIB as u64),
        ];
        engine.testkit_weights_step(&step, base + SEC * sec).await;
    }
    let resent = kit.system.updates();
    assert!(!resent.is_empty(), "measured weights were resent");
    let limit = ChannelLimitReq {
        id: ids[0].clone(),
        bytes_per_sec: Some(1_000 * KIB as u64),
    };
    engine.channel_set_limit(limit).await.unwrap();
    wait_until(WAIT, || kit.system.updates().len() > resent.len()).await;
    let updates = kit.system.updates();
    assert_eq!(
        updates.last().unwrap()[0].limit_bps,
        Some(1_000 * KIB as u64)
    );
    for update in &updates {
        assert_eq!(healthy(update), vec![true, true, false], "{update:?}");
    }
    engine.shutdown();
}

/// An item queued while no channel is eligible yet (as at boot, every channel `checking`).
async fn add_while_none_eligible(kit: &Testkit, engine: &Arc<Engine>, save: &TempDir) -> String {
    let url = kit.server.file_url().to_string();
    let token = engine.link_probe(probe_req(url)).await.unwrap().token;
    for id in kit.channel_ids() {
        kit.net.set_internet(&id, false);
    }
    wait_until(WAIT, || engine.session().active_channel_ids.is_empty()).await;
    let req = DownloadAddReq {
        source: AddSource::Http {
            token,
            mirrors: None,
        },
        save_dir: save.path().to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    engine.download_add(req).await.unwrap().id
}

/// fast_timing health round: 1.5 s interval + 0.3 s timeout.
const ROUND: Duration = Duration::from_millis(1_800);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_waits_one_health_round_for_an_eligible_channel() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    let source = data(4 * MIB);
    kit.server.set_file(source.clone());
    let save = TempDir::new("elig-boot");
    let item = add_while_none_eligible(&kit, &engine, &save).await;
    tokio::time::sleep(ROUND / 4).await;
    kit.net.set_internet(&ids[0], true);
    let done = wait_state(&kit, &item, DownloadState::Completed, LONG).await;
    let file = std::fs::read(save.path().join(&done.name)).unwrap();
    assert_eq!(sha(&file), sha(&source));

    kit.net.set_internet(&ids[1], true);
    wait_until(WAIT, || engine.session().active_channel_ids.len() == 2).await;
    let added = Instant::now();
    let item = add_while_none_eligible(&kit, &engine, &save).await;
    let failed = wait_state(&kit, &item, DownloadState::Error, LONG).await;
    assert!(
        added.elapsed() >= ROUND,
        "failed before the round: {:?}",
        added.elapsed()
    );
    assert_eq!(failed.error.map(|e| e.code), Some(ErrorCode::NoChannels));
    engine.shutdown();
}

/// An item that names no channel follows Eligibility too: a backup default route stays free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_without_channels_skips_an_ineligible_default_route() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    set_role(&engine, &ids[0], ChannelRole::Backup).await;
    let source = data(8 * MIB);
    kit.server.set_file(source.clone());
    let save = TempDir::new("elig-unnamed");
    let url = kit.server.file_url().to_string();
    let token = engine.link_probe(probe_req(url)).await.unwrap().token;
    let req = DownloadAddReq {
        source: AddSource::Http {
            token,
            mirrors: None,
        },
        save_dir: save.path().to_string_lossy().into_owned(),
        channel_ids: Vec::new(),
    };
    let item = engine.download_add(req).await.unwrap().id;
    let done = wait_state(&kit, &item, DownloadState::Completed, LONG).await;
    let file = std::fs::read(save.path().join(&done.name)).unwrap();
    assert_eq!(sha(&file), sha(&source));
    assert_eq!(payload(&kit, 0), 0, "backup default route carried payload");
    engine.shutdown();
}
