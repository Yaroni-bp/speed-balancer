//! T064 (FR-059 for torrents; SEC-AC caps = money) with testkit, DHT off and no trackers, so the
//! torrent never finds a peer: every channel capped → `waiting`/`dataCap`, paused in librqbit;
//! schedule open and a user resume never release it; "Reset now" does.
#![cfg(feature = "testkit")]

mod http_support;

use std::sync::Arc;
use std::time::Duration;

use http_support::{engine, listed, pause, resume, wait_until_async};
use sb_core::api::{
    AddSource, ChannelCapReq, ChannelIdReq, DataCapSetting, DownloadAddReq, DownloadState,
    DownloadSummary, WaitReason,
};
use sb_core::schedule::{LocalDate, LocalDateTime};
use sb_engine::Engine;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{TempDir, Testkit};

/// Smallest cap the contract allows.
const MIN_CAP: u64 = 10_000_000;
/// Longest gap between the record's state and librqbit following it (one record save).
const FOLLOW_WAIT: Duration = Duration::from_secs(5);
const TODAY: LocalDate = LocalDate {
    year: 2026,
    month: 12,
    day: 6,
};
/// Synthetic single-file `.torrent`: one 16 KiB piece, no trackers.
const TORRENT: &[u8] = b"d4:infod6:lengthi16384e4:name7:cap.bin12:piece lengthi16384e\
6:pieces20:aaaaaaaaaaaaaaaaaaaaee";

/// Clock pinned to noon of `TODAY`; DHT off before the first torrent action.
async fn launch(kit: &Testkit) -> Arc<Engine> {
    kit.clock
        .set_now(LocalDateTime::on(TODAY, 12 * 60).as_utc_ms());
    let engine = engine(kit, kit.config()).await;
    engine.set_torrent_dht(false);
    engine
}

async fn add_torrent(engine: &Arc<Engine>, save: &TempDir) -> DownloadSummary {
    let meta = engine.torrent_inspect_bytes(TORRENT).await.unwrap();
    let req = DownloadAddReq {
        source: AddSource::Torrent {
            token: meta.token,
            file_indexes: meta.files.iter().map(|f| f.index).collect(),
        },
        save_dir: save.path().to_string_lossy().into_owned(),
        channel_ids: Vec::new(),
    };
    engine.download_add(req).await.unwrap()
}

/// Every channel gets the smallest cap and reaches it.
async fn cap_all(engine: &Engine, kit: &Testkit) {
    for id in kit.channel_ids() {
        let cap = Some(DataCapSetting {
            cap_bytes: MIN_CAP,
            reset_day: 1,
        });
        let req = ChannelCapReq {
            id: id.clone(),
            cap,
        };
        engine.channel_set_cap(req).await.unwrap();
        engine.testkit_ledger_record(&id, MIN_CAP, 0);
    }
    engine.testkit_caps_tick().await;
}

/// The background caps ticker may win the hold or release: it changes the record, saves it, and only
/// then tells librqbit, while the test's own tick finds nothing left to do.
async fn wait_librqbit_paused(engine: &Engine, hash: &str, paused: bool) {
    let follows = || async { engine.testkit_torrent_paused(hash).await == Some(paused) };
    wait_until_async(FOLLOW_WAIT, follows).await;
}

async fn assert_cap_wait(engine: &Arc<Engine>, id: &str, hash: &str) {
    let row = listed(engine, id).await;
    assert_eq!(row.state, DownloadState::Waiting);
    assert_eq!(row.wait_reason, Some(WaitReason::DataCap));
    wait_librqbit_paused(engine, hash, true).await;
}

async fn assert_downloading(engine: &Arc<Engine>, id: &str, hash: &str) {
    let row = listed(engine, id).await;
    assert_eq!(row.state, DownloadState::Downloading);
    assert_eq!(row.wait_reason, None);
    wait_librqbit_paused(engine, hash, false).await;
}

/// `download:changed` transitions of the item into a `dataCap` wait (status ticks may re-emit).
fn cap_wait_events(kit: &Testkit, id: &str) -> usize {
    let waits = kit.sink.events().into_iter().filter_map(|(_, e)| match e {
        EngineEvent::DownloadChanged(s) if s.id == id => Some(s.wait_reason),
        _ => None,
    });
    let mut before = None;
    let mut count = 0;
    for wait in waits {
        let cap = Some(WaitReason::DataCap);
        count += usize::from(wait == cap && before != cap);
        before = wait;
    }
    count
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_channel_capped_holds_the_torrent_until_reset_now() {
    let kit = Testkit::start(2).await.unwrap();
    let engine = launch(&kit).await;
    let save = TempDir::new("caps-torrent");
    let added = add_torrent(&engine, &save).await;
    let (id, hash) = (added.id.clone(), added.torrent.unwrap().info_hash);
    engine.testkit_caps_tick().await;
    assert_downloading(&engine, &id, &hash).await;

    cap_all(&engine, &kit).await;
    assert_cap_wait(&engine, &id, &hash).await;
    engine.testkit_caps_tick().await;
    assert_eq!(
        cap_wait_events(&kit, &id),
        1,
        "one transition, not one per tick"
    );

    engine.schedule_tick().await;
    assert_cap_wait(&engine, &id, &hash).await;

    pause(&engine, &id).await;
    resume(&engine, &id).await;
    engine.testkit_caps_tick().await;
    assert_cap_wait(&engine, &id, &hash).await;

    for id in kit.channel_ids() {
        engine.channel_cap_reset(ChannelIdReq { id }).await.unwrap();
    }
    assert_downloading(&engine, &id, &hash).await;
}
