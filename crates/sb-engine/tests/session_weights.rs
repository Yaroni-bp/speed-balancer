//! T026 (D28) with a fake `SystemMode` and a fake clock: System-wide starts with equal weights, resends
//! once the channels are measured under load, ignores small drift and never resends more than once per 10 s.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use sb_core::api::{ChannelId, Session, SessionMode, SessionStartReq};
use sb_core::flow::weights::{EQUAL_WEIGHT, RESEND_INTERVAL};
use sb_core::ipc::ChannelSpec;
use sb_engine::Engine;
use sb_engine::testkit::{Testkit, fast_timing};

const WAIT: Duration = Duration::from_secs(5);
const MIB: u64 = 1024 * 1024;
const SEC: Duration = Duration::from_secs(1);

async fn launch(kit: &Testkit) -> Arc<Engine> {
    let config = kit.config().with_timing(fast_timing());
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    engine.recover_at_launch().await;
    engine.start();
    engine
}

async fn wait_session(engine: &Engine, pred: impl Fn(&Session) -> bool) {
    let deadline = Instant::now() + WAIT;
    while !pred(&engine.session()) {
        assert!(
            Instant::now() < deadline,
            "timed out: {:#?}",
            engine.session()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// App-only stopped, then System-wide with both fake channels healthy.
async fn system_wide(engine: &Engine) {
    wait_session(engine, |s| s.active_channel_ids.len() == 2).await;
    engine.session_stop().await.unwrap();
    let req = SessionStartReq {
        mode: SessionMode::SystemWide,
        confirm_vpn: false,
    };
    engine.session_start(req).await.unwrap();
}

fn weights(specs: &[ChannelSpec]) -> Vec<u32> {
    specs.iter().map(|s| s.weight).collect()
}

/// `n` one-second samples per channel in one step (the fake clock moves once per step).
fn samples(per_channel: &[(&ChannelId, u64, usize)]) -> Vec<(ChannelId, u64)> {
    per_channel
        .iter()
        .flat_map(|(id, bps, n)| std::iter::repeat_n(((*id).clone(), *bps), *n))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn equal_at_start_then_one_update_once_measured_and_none_for_small_drift() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    system_wide(&engine).await;
    let start = &kit.system.starts()[0];
    assert_eq!(weights(&start.channels), vec![EQUAL_WEIGHT; 2]);
    let base = Instant::now();
    for sec in 1..=9 {
        let step = samples(&[(&ids[0], 4 * MIB, 1), (&ids[1], MIB, 1)]);
        engine.testkit_weights_step(&step, base + SEC * sec).await;
    }
    assert!(
        kit.system.updates().is_empty(),
        "9 loaded samples: still equal"
    );
    let step = samples(&[(&ids[0], 4 * MIB, 1), (&ids[1], MIB, 1)]);
    engine.testkit_weights_step(&step, base + SEC * 10).await;
    let updates = kit.system.updates();
    assert_eq!(updates.len(), 1, "the equal→measured switch");
    assert_eq!(weights(&updates[0]), vec![4096, 1024]);
    // 4.5 MiB/s against the sent 4 MiB/s: at most +12.5 %, never resent.
    for sec in 11..=120 {
        let step = samples(&[(&ids[0], 9 * MIB / 2, 1), (&ids[1], MIB, 1)]);
        engine.testkit_weights_step(&step, base + SEC * sec).await;
    }
    assert_eq!(kit.system.updates().len(), 1);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_new_session_starts_equal_again() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    system_wide(&engine).await;
    let base = Instant::now();
    for sec in 1..=10 {
        let step = samples(&[(&ids[0], 8 * MIB, 1), (&ids[1], MIB, 1)]);
        engine.testkit_weights_step(&step, base + SEC * sec).await;
    }
    assert_eq!(weights(&kit.system.updates()[0]), vec![8192, 1024]);
    engine.session_stop().await.unwrap();
    system_wide(&engine).await;
    let restart = &kit.system.starts()[1];
    assert_eq!(weights(&restart.channels), vec![EQUAL_WEIGHT; 2]);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_oscillating_weight_is_resent_at_most_once_per_ten_seconds() {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    system_wide(&engine).await;
    let base = Instant::now();
    let mut resent_at = Vec::new();
    for sec in 1..=90_u32 {
        // Enough samples per step that channel 1's weight swings well past ±25 % every second.
        let bps = if sec % 2 == 0 { 8 * MIB } else { 2 * MIB };
        let step = samples(&[(&ids[0], bps, 40), (&ids[1], MIB, 10)]);
        let before = kit.system.updates().len();
        engine.testkit_weights_step(&step, base + SEC * sec).await;
        if kit.system.updates().len() > before {
            resent_at.push(sec);
        }
    }
    let interval = u32::try_from(RESEND_INTERVAL.as_secs()).unwrap();
    assert!(resent_at.len() >= 5, "drift is resent: {resent_at:?}");
    assert!(
        resent_at.windows(2).all(|p| p[1] - p[0] >= interval),
        "{resent_at:?}"
    );
    engine.shutdown();
}
