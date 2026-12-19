//! T032 acceptance: the schedule gate on a fake clock. Closed → queued/downloading items wait with
//! progress kept, user-paused ones untouched; open → back to the queue (max active applies);
//! adds while closed wait; "Start now" runs at once and ends on user pause or completion;
//! `settings_update` re-evaluates at once and always emits `schedule:changed`.
#![cfg(feature = "testkit")]

mod http_support;

use std::sync::Arc;
use std::time::Duration;

use http_support::*;
use sb_core::api::{
    DownloadIdReq, DownloadState, ErrorCode, Schedule, ScheduleStatus, SettingsUpdateReq,
    WaitReason,
};
use sb_core::schedule::{LocalDate, LocalDateTime};
use sb_engine::platform::{EngineEvent, LocalClock, ScheduleChange, ScheduleToast};
use sb_engine::testkit::{TempDir, Testkit};
use sb_engine::{Engine, EngineConfig};

const START_MIN: u16 = 60;
const STOP_MIN: u16 = 7 * 60;
const SHORT: Duration = Duration::from_secs(20);

/// 01:00 → 07:00 every day.
fn window(enabled: bool) -> Schedule {
    Schedule {
        enabled,
        days: (0..7).collect(),
        start_min: START_MIN,
        stop_min: STOP_MIN,
    }
}

/// Local time on December 2026; the 7th is a Monday.
fn local(day: u8, hour: u16, minute: u16) -> LocalDateTime {
    let date = LocalDate {
        year: 2026,
        month: 12,
        day,
    };
    LocalDateTime::on(date, hour * 60 + minute)
}

fn set_clock(kit: &Testkit, at: LocalDateTime) {
    kit.clock.set_now(kit.clock.to_epoch_ms(at));
}

/// Engine on one channel; the file trickles so items stay `downloading` until unthrottled.
async fn gated_engine(kit: &Testkit, schedule: Schedule, max_active: u8) -> Arc<Engine> {
    kit.server.set_file(data(16 * MIB));
    kit.server.set_throttle(Some(256 * KIB as u64));
    let mut config: EngineConfig = kit.config();
    config.defaults.download_dir = "C:\\Users\\test\\Downloads".to_owned();
    config.defaults.max_active_downloads = max_active;
    config.defaults.schedule = schedule;
    engine(kit, config).await
}

fn last_change(kit: &Testkit) -> Option<ScheduleChange> {
    kit.sink
        .events()
        .into_iter()
        .rev()
        .find_map(|(_, e)| match e {
            EngineEvent::ScheduleChanged(c) => Some(c),
            _ => None,
        })
}

fn changes(kit: &Testkit) -> usize {
    let events = kit.sink.events();
    let is_change = |e: &EngineEvent| matches!(e, EngineEvent::ScheduleChanged(_));
    events.iter().filter(|(_, e)| is_change(e)).count()
}

async fn state_of(engine: &Arc<Engine>, id: &str) -> DownloadState {
    listed(engine, id).await.state
}

fn id_req(id: &str) -> DownloadIdReq {
    DownloadIdReq { id: id.to_owned() }
}

fn schedule_req(schedule: Schedule) -> SettingsUpdateReq {
    SettingsUpdateReq {
        schedule: Some(schedule),
        ..Default::default()
    }
}

/// The last `schedule:changed` matches `status` and `toast`, and its wire payload is the bare status.
fn assert_change(kit: &Testkit, status: ScheduleStatus, toast: Option<ScheduleToast>) {
    let change = last_change(kit).unwrap();
    assert_eq!((change.status, change.toast), (status, toast));
    let json = serde_json::to_value(EngineEvent::ScheduleChanged(change)).unwrap();
    assert_eq!(json, serde_json::to_value(status).unwrap(), "bare payload");
}

/// Three items at max active 1 while open: A runs, B queues, C is paused by the user.
async fn running_queued_paused(engine: &Arc<Engine>, kit: &Testkit, save: &TempDir) -> [String; 3] {
    let url = kit.server.file_url();
    let a = add(engine, kit, &url, save.path()).await;
    let b = add(engine, kit, &url, save.path()).await;
    let c = add(engine, kit, &url, save.path()).await;
    pause(engine, &c.id).await;
    wait_state(kit, &a.id, DownloadState::Downloading, SHORT).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(state_of(engine, &b.id).await, DownloadState::Queued);
    [a.id, b.id, c.id]
}

/// Exactly one of `ids` runs and the rest are queued (max active 1).
async fn one_runs_rest_queued(engine: &Arc<Engine>, ids: &[&String]) -> bool {
    let mut running = 0;
    let mut queued = 0;
    for id in ids {
        match state_of(engine, id).await {
            DownloadState::Probing | DownloadState::Downloading => running += 1,
            DownloadState::Queued => queued += 1,
            _ => {}
        }
    }
    running == 1 && queued == ids.len() - 1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closed_window_holds_items_with_progress_and_leaves_user_paused_alone() {
    let kit = kit(1).await;
    set_clock(&kit, local(7, 2, 0));
    let engine = gated_engine(&kit, window(true), 1).await;
    let save = TempDir::new("gate-hold");
    let [a, b, c] = running_queued_paused(&engine, &kit, &save).await;

    set_clock(&kit, local(7, 7, 0));
    engine.schedule_tick().await;
    for id in [&a, &b] {
        let held = listed(&engine, id).await;
        assert_eq!(held.state, DownloadState::Waiting, "{id}");
        assert_eq!(held.wait_reason, Some(WaitReason::Schedule));
    }
    assert!(listed(&engine, &a).await.done_bytes > 0, "progress kept");
    assert_eq!(state_of(&engine, &c).await, DownloadState::Paused);
    let closed = ScheduleStatus {
        open: false,
        next_start_at: Some(kit.clock.to_epoch_ms(local(8, 1, 0))),
        next_stop_at: None,
    };
    let toast = ScheduleToast {
        opened: false,
        minute: START_MIN,
    };
    assert_change(&kit, closed, Some(toast));
    assert_eq!(engine.schedule_status(), closed);

    // A quiet tick changes nothing and emits nothing.
    let before = changes(&kit);
    engine.schedule_tick().await;
    assert_eq!(changes(&kit), before);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn opening_window_releases_waiting_items_through_the_queue() {
    let kit = kit(1).await;
    set_clock(&kit, local(7, 2, 0));
    let engine = gated_engine(&kit, window(true), 1).await;
    let save = TempDir::new("gate-open");
    let [a, b, c] = running_queued_paused(&engine, &kit, &save).await;
    set_clock(&kit, local(7, 7, 0));
    engine.schedule_tick().await;

    // Tuesday 01:00: both leave `waiting`; max active 1 → one runs, one queues.
    set_clock(&kit, local(8, 1, 0));
    engine.schedule_tick().await;
    let opened = ScheduleStatus {
        open: true,
        next_start_at: Some(kit.clock.to_epoch_ms(local(9, 1, 0))),
        next_stop_at: Some(kit.clock.to_epoch_ms(local(8, 7, 0))),
    };
    let toast = ScheduleToast {
        opened: true,
        minute: STOP_MIN,
    };
    assert_change(&kit, opened, Some(toast));
    wait_until_async(SHORT, || async {
        one_runs_rest_queued(&engine, &[&a, &b]).await
    })
    .await;
    assert_eq!(listed(&engine, &a).await.wait_reason, None);
    assert_eq!(state_of(&engine, &c).await, DownloadState::Paused);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adds_wait_while_closed_and_start_now_bypasses_the_schedule() {
    let kit = kit(1).await;
    set_clock(&kit, local(7, 10, 0));
    let engine = gated_engine(&kit, window(true), 1).await;
    assert!(!engine.schedule_status().open);
    let save = TempDir::new("start-now");
    let url = kit.server.file_url();
    let a = add(&engine, &kit, &url, save.path()).await;
    let b = add(&engine, &kit, &url, save.path()).await;
    let held = (DownloadState::Waiting, Some(WaitReason::Schedule));
    assert_eq!((a.state, a.wait_reason), held);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(state_of(&engine, &a.id).await, DownloadState::Waiting);

    // Both "Start now": they run at once, beyond max active 1, and a tick leaves them alone.
    for item in [&a, &b] {
        let started = engine.download_start_now(id_req(&item.id)).await.unwrap();
        let fields = (started.state, started.wait_reason, started.start_now);
        assert_eq!(fields, (DownloadState::Queued, None, true));
    }
    wait_state(&kit, &a.id, DownloadState::Downloading, SHORT).await;
    wait_state(&kit, &b.id, DownloadState::Downloading, SHORT).await;
    engine.schedule_tick().await;
    assert_eq!(state_of(&engine, &a.id).await, DownloadState::Downloading);
    start_now_ends(&engine, &kit, &a.id, &b.id).await;
    engine.shutdown();
}

/// A user pause ends "Start now" (a resume while closed waits again); so does completion.
async fn start_now_ends(engine: &Arc<Engine>, kit: &Testkit, finishing: &str, pausing: &str) {
    let paused = pause(engine, pausing).await;
    assert_eq!(
        (paused.state, paused.start_now),
        (DownloadState::Paused, false)
    );
    let resumed = resume(engine, pausing).await;
    assert_eq!(resumed.state, DownloadState::Waiting);

    kit.server.set_throttle(None);
    let done = wait_state(kit, finishing, DownloadState::Completed, LONG).await;
    assert!(!done.start_now);
    let again = engine
        .download_start_now(id_req(finishing))
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::InvalidState);
    let unknown = id_req("00000000-0000-4000-8000-0000000000ff");
    let missing = engine.download_start_now(unknown).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_update_reevaluates_at_once_and_always_emits() {
    let kit = kit(1).await;
    set_clock(&kit, local(7, 10, 0));
    let engine = gated_engine(&kit, window(false), 3).await;
    assert!(engine.schedule_status().open);
    let save = TempDir::new("edit");
    let a = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_state(&kit, &a.id, DownloadState::Downloading, SHORT).await;

    engine
        .update_settings(schedule_req(window(true)))
        .await
        .unwrap();
    assert_eq!(state_of(&engine, &a.id).await, DownloadState::Waiting);
    assert!(!last_change(&kit).unwrap().status.open);

    // Any edit re-emits the (unchanged) status so the toolbar is never stale.
    let before = changes(&kit);
    let other = SettingsUpdateReq {
        max_active_downloads: Some(2),
        ..Default::default()
    };
    engine.update_settings(other).await.unwrap();
    assert_eq!(changes(&kit), before + 1);
    assert_eq!(last_change(&kit).unwrap().toast, None);

    let same_time = Schedule {
        stop_min: START_MIN,
        ..window(true)
    };
    let err = engine
        .update_settings(schedule_req(same_time))
        .await
        .unwrap_err();
    assert_eq!(err, sb_core::api::AppError::invalid_input("schedule"));
    assert_eq!(engine.settings().schedule, window(true));

    engine
        .update_settings(schedule_req(window(false)))
        .await
        .unwrap();
    let status = last_change(&kit).unwrap().status;
    assert_eq!((status.open, status.next_start_at), (true, None));
    wait_state(&kit, &a.id, DownloadState::Downloading, SHORT).await;
    engine.shutdown();
}
