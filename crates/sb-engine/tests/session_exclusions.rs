//! T056 with a fake `SystemMode`: `setExclusions` goes once after `start` and once per list change, only
//! while System-wide runs (never while off or in App-only).
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use sb_core::api::{ExclusionPathReq, Session, SessionMode, SessionStartReq};
use sb_core::exclusions::{ExclusionKey, key};
use sb_engine::Engine;
use sb_engine::testkit::{Testkit, fast_timing};

const WAIT: Duration = Duration::from_secs(5);
/// Long enough for the exclusion sync task to have sent anything it was going to send.
const SETTLE: Duration = Duration::from_millis(300);
const GAME: &str = r"C:\Games\game.exe";
const LAUNCHER: &str = r"D:\Launcher\launcher.exe";
const TOOL: &str = r"C:\Tools\tool.exe";

async fn launch(kit: &Testkit) -> Arc<Engine> {
    let config = kit.config().with_timing(fast_timing());
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    engine.recover_at_launch().await;
    engine.start();
    engine
}

async fn wait_until(what: &str, pred: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !pred() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_session(engine: &Engine, pred: impl Fn(&Session) -> bool) {
    wait_until("session", || pred(&engine.session())).await;
}

fn req(path: &str) -> ExclusionPathReq {
    ExclusionPathReq {
        path: path.to_owned(),
    }
}

fn keys(paths: &[&str]) -> Vec<ExclusionKey> {
    paths.iter().map(|p| key(p).unwrap()).collect()
}

fn start(mode: SessionMode) -> SessionStartReq {
    SessionStartReq {
        mode,
        confirm_vpn: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sent_after_start_and_per_change_only_while_system_wide_runs() {
    let kit = Testkit::start(2).await.unwrap();
    let engine = launch(&kit).await;
    wait_session(&engine, |s| s.active_channel_ids.len() == 2).await;

    // App-only, then off: list changes stay in the app.
    engine.exclusion_add(req(GAME)).await.unwrap();
    engine.session_stop().await.unwrap();
    engine.exclusion_add(req(LAUNCHER)).await.unwrap();
    tokio::time::sleep(SETTLE).await;
    assert!(kit.system.exclusion_sets().is_empty(), "App-only/off: none");

    // System-wide start: exactly one call, after `start`, with the whole set.
    engine
        .session_start(start(SessionMode::SystemWide))
        .await
        .unwrap();
    tokio::time::sleep(SETTLE).await;
    assert_eq!(kit.system.exclusion_sets(), vec![keys(&[GAME, LAUNCHER])]);
    let calls = kit.system.calls();
    let at = |name: &str| calls.iter().position(|c| c == name).unwrap();
    assert!(at("start") < at("set_exclusions"));

    // Each change: one more call with the whole new set.
    engine.exclusion_add(req(TOOL)).await.unwrap();
    wait_until("add sent", || kit.system.exclusion_sets().len() == 2).await;
    engine.exclusion_remove(req(GAME)).await.unwrap();
    wait_until("remove sent", || kit.system.exclusion_sets().len() == 3).await;
    tokio::time::sleep(SETTLE).await;
    let sets = kit.system.exclusion_sets();
    assert_eq!(sets.len(), 3, "one call per change");
    assert_eq!(sets[1], keys(&[GAME, LAUNCHER, TOOL]));
    assert_eq!(sets[2], keys(&[LAUNCHER, TOOL]));

    // Off again: nothing more.
    engine.session_stop().await.unwrap();
    engine.exclusion_add(req(GAME)).await.unwrap();
    tokio::time::sleep(SETTLE).await;
    assert_eq!(kit.system.exclusion_sets().len(), 3);
}
