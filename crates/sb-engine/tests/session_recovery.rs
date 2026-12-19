//! T010 acceptance with a fake `SystemMode`: session start/stop rules, System-wide never auto-restored,
//! crash-recovery decisions and the rule that nothing but `session_start`/`network_restore` elevates.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use sb_core::api::{
    AppNotice, Balancing, ChannelSelectReq, ErrorCode, Session, SessionBalancingReq, SessionMode,
    SessionStartReq, SessionState,
};
use sb_core::flow::weights::EQUAL_WEIGHT;
use sb_engine::Engine;
use sb_engine::platform::{EngineEvent, LeftoverStatus};
use sb_engine::testkit::{Testkit, fast_timing};

const WAIT: Duration = Duration::from_secs(5);
/// Calls that raise UAC (helper launch or elevated restore).
const ELEVATING: [&str; 2] = ["start", "restore"];

async fn kit(channels: u8) -> Testkit {
    Testkit::start(channels).await.unwrap()
}

/// What src-tauri does at launch: recovery first, then the engine tasks.
async fn launch(kit: &Testkit) -> (Arc<Engine>, Vec<AppNotice>) {
    let config = kit.config().with_timing(fast_timing());
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    let notices = engine.recover_at_launch().await;
    engine.start();
    (engine, notices)
}

async fn wait_session(engine: &Engine, pred: impl Fn(&Session) -> bool) -> Session {
    let deadline = Instant::now() + WAIT;
    loop {
        let session = engine.session();
        if pred(&session) {
            return session;
        }
        assert!(
            Instant::now() < deadline,
            "timed out; session: {session:#?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_healthy(engine: &Engine, n: usize) {
    wait_session(engine, |s| s.active_channel_ids.len() == n).await;
}

fn req(mode: SessionMode, confirm_vpn: bool) -> SessionStartReq {
    SessionStartReq { mode, confirm_vpn }
}

/// Off (App-only stopped), then System-wide started with every fake channel healthy.
async fn system_wide(engine: &Engine, healthy: usize) -> Session {
    wait_healthy(engine, healthy).await;
    engine.session_stop().await.unwrap();
    let start = engine.session_start(req(SessionMode::SystemWide, false));
    start.await.unwrap()
}

fn count(kit: &Testkit, call: &str) -> usize {
    kit.system.calls().iter().filter(|c| *c == call).count()
}

fn elevations(kit: &Testkit) -> usize {
    ELEVATING.iter().map(|c| count(kit, c)).sum()
}

fn code(result: Result<Session, sb_core::api::AppError>) -> ErrorCode {
    result.unwrap_err().code
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_run_is_app_only_active_without_any_helper_call() {
    let kit = kit(2).await;
    let (engine, notices) = launch(&kit).await;
    let session = engine.session();
    assert_eq!(
        (session.mode, session.state),
        (SessionMode::AppOnly, SessionState::Active)
    );
    assert!(session.started_at.is_some() && engine.combining());
    assert!(notices.is_empty());
    // Only the read-only leftover check runs at launch.
    assert_eq!(kit.system.calls(), vec!["leftover_check"]);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_only_stop_is_remembered_and_the_next_launch_is_off() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    let session = engine.session_stop().await.unwrap();
    assert_eq!(session.state, SessionState::Off);
    assert!(session.started_at.is_none() && !engine.combining());
    assert!(
        !engine
            .store()
            .load_settings(&engine.settings())
            .await
            .session_was_active
    );
    engine.shutdown();
    let (again, _) = launch(&kit).await;
    assert_eq!(again.session().state, SessionState::Off);
    assert!(!again.combining());
    assert_eq!(count(&kit, "stop"), 0, "App-only stop needs no helper");
    again.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_system_wide_session_restarts_off_and_never_auto_starts() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    assert_eq!(system_wide(&engine, 2).await.state, SessionState::Active);
    engine.shutdown();
    kit.system.set_leftover(LeftoverStatus::RestoreNeeded);
    let (again, notices) = launch(&kit).await;
    let session = again.session();
    assert_eq!(
        (session.mode, session.state),
        (SessionMode::SystemWide, SessionState::Off)
    );
    assert!(!again.combining());
    assert_eq!(notices, vec![AppNotice::NetworkRestoreNeeded]);
    // Channel churn and time must not elevate either.
    let id = kit.channel_ids()[1].clone();
    kit.net.kill(&id);
    tokio::time::sleep(Duration::from_millis(800)).await;
    kit.net.revive(&id);
    wait_healthy(&again, 2).await;
    assert_eq!((count(&kit, "start"), count(&kit, "restore")), (1, 0));
    again.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vpn_needs_confirmation_and_declined_uac_stays_off() {
    let kit = kit(2).await;
    kit.net.set_vpn(true);
    let (engine, _) = launch(&kit).await;
    wait_session(&engine, |s| s.vpn_active).await;
    wait_healthy(&engine, 2).await;
    engine.session_stop().await.unwrap();
    let unconfirmed = engine
        .session_start(req(SessionMode::SystemWide, false))
        .await;
    assert_eq!(code(unconfirmed), ErrorCode::VpnConfirmRequired);
    assert_eq!(count(&kit, "start"), 0);
    kit.system
        .set_fail_start(Some(ErrorCode::ElevationDeclined));
    let declined = engine
        .session_start(req(SessionMode::SystemWide, true))
        .await;
    assert_eq!(code(declined), ErrorCode::ElevationDeclined);
    let session = engine.session();
    assert_eq!((session.state, session.error), (SessionState::Off, None));
    assert!(!engine.combining());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_start_or_stop_while_starting_is_busy() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    wait_healthy(&engine, 2).await;
    engine.session_stop().await.unwrap();
    kit.system.set_start_delay(Duration::from_millis(600));
    let first = tokio::spawn({
        let engine = engine.clone();
        async move {
            engine
                .session_start(req(SessionMode::SystemWide, false))
                .await
        }
    });
    wait_session(&engine, |s| s.state == SessionState::Starting).await;
    let second = engine
        .session_start(req(SessionMode::SystemWide, false))
        .await;
    assert_eq!(code(second), ErrorCode::SessionBusy);
    assert_eq!(code(engine.session_stop().await), ErrorCode::SessionBusy);
    assert_eq!(first.await.unwrap().unwrap().state, SessionState::Active);
    assert_eq!(count(&kit, "start"), 1);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn specs_have_one_default_and_a_channel_change_sends_one_update() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let (engine, _) = launch(&kit).await;
    let session = system_wide(&engine, 2).await;
    assert!(session.started_at.is_some() && engine.combining());
    let spec = &kit.system.starts()[0];
    assert_eq!(spec.channels.len(), 2);
    // D28: equal weights at start and in updates until measured (health probes are not load).
    assert!(spec.channels.iter().all(|c| c.weight == EQUAL_WEIGHT));
    let defaults: Vec<u64> = spec
        .channels
        .iter()
        .filter(|c| c.is_default)
        .map(|c| c.luid)
        .collect();
    assert_eq!(
        defaults,
        vec![1],
        "the default route channel (testkit channel 1)"
    );
    let deselect = ChannelSelectReq {
        id: ids[1].clone(),
        selected: false,
    };
    engine.select_channel(deselect).await.unwrap();
    wait_session(&engine, |s| s.state == SessionState::Paused).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let updates = kit.system.updates();
    assert_eq!(updates.len(), 1, "one change → one update");
    assert_eq!(updates[0].len(), 1);
    assert_eq!(updates[0][0].weight, EQUAL_WEIGHT);
    let reselect = ChannelSelectReq {
        id: ids[1].clone(),
        selected: true,
    };
    engine.select_channel(reselect).await.unwrap();
    wait_session(&engine, |s| s.state == SessionState::Active).await;
    assert_eq!(kit.system.updates().len(), 2);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_ends_off_in_time_or_reports_an_error() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    system_wide(&engine, 2).await;
    let started = Instant::now();
    let session = engine.session_stop().await.unwrap();
    assert!(started.elapsed() < WAIT);
    assert_eq!(
        (session.state, session.started_at),
        (SessionState::Off, None)
    );
    assert_eq!(count(&kit, "stop"), 1);
    engine
        .session_start(req(SessionMode::SystemWide, false))
        .await
        .unwrap();
    kit.system.set_stop_delay(Duration::from_secs(2));
    assert_eq!(code(engine.session_stop().await), ErrorCode::HelperFailed);
    assert_eq!(engine.session().state, SessionState::Error);
    engine.shutdown();
}

/// qa/security-T010 F1: a failed helper stop must not end silently; leftovers raise the Restore banner.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_stop_runs_the_leftover_check_and_raises_the_restore_notice() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    system_wide(&engine, 2).await;
    kit.system.set_leftover(LeftoverStatus::RestoreNeeded);
    // Longer than `fast_timing`'s helper stop timeout: the stop fails.
    kit.system.set_stop_delay(Duration::from_secs(2));
    assert_eq!(code(engine.session_stop().await), ErrorCode::HelperFailed);
    assert_eq!(engine.session().state, SessionState::Error);
    assert!(engine.restore_needed());
    let notice = EngineEvent::Notice(AppNotice::NetworkRestoreNeeded);
    assert!(kit.sink.wait_for(WAIT, |e| *e == notice).await.is_some());
    assert_eq!(count(&kit, "restore"), 0, "the check never elevates");
    let blocked = engine
        .session_start(req(SessionMode::SystemWide, false))
        .await;
    assert_eq!(code(blocked), ErrorCode::InvalidState);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_left_after_a_crash_gives_the_restored_notice_without_restore() {
    let kit = kit(2).await;
    kit.system.set_leftover(LeftoverStatus::NothingLeft);
    let (engine, notices) = launch(&kit).await;
    assert_eq!(notices, vec![AppNotice::NetworkRestoredAfterCrash]);
    assert!(!engine.restore_needed());
    assert_eq!(elevations(&kit), 0);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_leftovers_block_system_wide_until_the_user_restores() {
    let kit = kit(2).await;
    kit.system.set_leftover(LeftoverStatus::RestoreNeeded);
    let (engine, notices) = launch(&kit).await;
    assert_eq!(notices, vec![AppNotice::NetworkRestoreNeeded]);
    assert!(engine.restore_needed());
    assert_eq!(
        elevations(&kit),
        0,
        "leftovers never trigger elevation by themselves"
    );
    wait_healthy(&engine, 2).await;
    engine.session_stop().await.unwrap();
    let blocked = engine
        .session_start(req(SessionMode::SystemWide, false))
        .await;
    assert_eq!(code(blocked), ErrorCode::InvalidState);
    kit.system
        .set_fail_restore(Some(ErrorCode::ElevationDeclined));
    let declined = engine.network_restore().await.unwrap_err();
    assert_eq!(declined.code, ErrorCode::ElevationDeclined);
    assert!(engine.restore_needed(), "declined UAC keeps the banner");
    kit.system.set_fail_restore(None);
    assert!(engine.network_restore().await.unwrap().restored);
    assert_eq!(count(&kit, "restore"), 2, "one restore per user action");
    assert!(!engine.restore_needed());
    engine
        .session_start(req(SessionMode::SystemWide, false))
        .await
        .unwrap();
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_helper_ends_in_error_then_the_leftover_notice_without_restore() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    system_wide(&engine, 2).await;
    kit.system.set_leftover(LeftoverStatus::RestoreNeeded);
    engine.on_helper_lost().await;
    let session = engine.session();
    assert_eq!(session.state, SessionState::Error);
    assert_eq!(session.error.map(|e| e.code), Some(ErrorCode::HelperLost));
    assert!(!engine.combining() && engine.restore_needed());
    let notice = EngineEvent::Notice(AppNotice::NetworkRestoreNeeded);
    assert!(kit.sink.wait_for(WAIT, |e| *e == notice).await.is_some());
    assert_eq!((count(&kit, "start"), count(&kit, "restore")), (1, 0));
    assert_eq!(
        engine.session_stop().await.unwrap().state,
        SessionState::Off
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn balancing_is_saved_while_off_and_sent_to_a_running_helper() {
    let kit = kit(2).await;
    let (engine, _) = launch(&kit).await;
    let max = SessionBalancingReq {
        balancing: Balancing::MaxSpeed,
    };
    let session = engine.session_set_balancing(max.clone()).await.unwrap();
    assert_eq!(session.balancing, Balancing::MaxSpeed);
    assert_eq!(engine.settings().balancing, Balancing::MaxSpeed);
    assert_eq!(count(&kit, "set_balancing"), 0);
    system_wide(&engine, 2).await;
    assert_eq!(kit.system.starts()[0].balancing, Balancing::MaxSpeed);
    let compatible = SessionBalancingReq {
        balancing: Balancing::Compatible,
    };
    engine.session_set_balancing(compatible).await.unwrap();
    assert_eq!(count(&kit, "set_balancing"), 1);
    engine.shutdown();
}
