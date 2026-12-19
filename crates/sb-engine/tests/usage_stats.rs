//! T069 (L10, FR-065..FR-067; SEC-AC) with testkit and a pinned fake clock: statistics count the
//! ledger's bytes exactly once per channel and day, and `stats_clear` never touches data caps.
#![cfg(feature = "testkit")]

mod http_support;

use std::sync::Arc;

use http_support::{LONG, MIB, add, data, engine, wait_state};
use sb_core::api::{
    ChannelCapReq, ChannelId, DataCapSetting, DownloadState, StatsHistoryReq, StatsRange,
    UsageHistory,
};
use sb_core::schedule::{LocalDate, LocalDateTime};
use sb_core::usage::format_date;
use sb_engine::Engine;
use sb_engine::testkit::{TempDir, Testkit, fast_timing};
use serde_json::{Value, json};

const TODAY: LocalDate = LocalDate {
    year: 2026,
    month: 12,
    day: 6,
};
/// Smallest cap the contract allows.
const MIN_CAP: u64 = 10_000_000;
const GHOST: &str = "{d4e5f6a7-0000-4000-8000-000000000005}";

fn at(date: LocalDate, minute: u16) -> i64 {
    LocalDateTime::on(date, minute).as_utc_ms()
}

fn day(offset: i64) -> LocalDate {
    LocalDate::from_days(TODAY.to_days() + offset)
}

/// Testkit with the clock pinned to noon of `TODAY` (UTC offset 0).
async fn kit(channels: u8) -> Testkit {
    let kit = Testkit::start(channels).await.unwrap();
    kit.clock.set_now(at(TODAY, 12 * 60));
    kit
}

async fn launch(kit: &Testkit) -> Arc<Engine> {
    engine(kit, kit.config().with_timing(fast_timing())).await
}

async fn history(engine: &Engine, range: StatsRange) -> UsageHistory {
    engine
        .stats_history(StatsHistoryReq { range })
        .await
        .unwrap()
}

/// `(down, up)` of a channel in a bucket of the 7-day view (6 = today).
fn bytes_on(h: &UsageHistory, bucket: usize, id: &str) -> (u64, u64) {
    h.buckets[bucket]
        .values
        .iter()
        .find(|v| v.id == id)
        .map_or((0, 0), |v| (v.down_bytes, v.up_bytes))
}

fn path(kit: &Testkit, name: &str) -> std::path::PathBuf {
    kit.data_dir.path().join(name)
}

fn usage_json(kit: &Testkit) -> Value {
    serde_json::from_slice(&std::fs::read(path(kit, "usage.json")).unwrap()).unwrap()
}

fn stored_day(file: &Value, id: &str, date: LocalDate) -> (u64, u64) {
    let pair = &file["channels"][id]["days"][format_date(date)];
    (pair[0].as_u64().unwrap(), pair[1].as_u64().unwrap())
}

/// Downloads 32 MiB over every channel; returns the ledger `(rx, tx)` per channel afterwards.
async fn download_all(kit: &Testkit, engine: &Arc<Engine>, ids: &[ChannelId]) -> Vec<(u64, u64)> {
    kit.server.set_file(data(32 * MIB));
    let save = TempDir::new("usage");
    let item = add(engine, kit, &kit.server.file_url(), save.path()).await;
    wait_state(kit, &item.id, DownloadState::Completed, LONG).await;
    let ledger: Vec<(u64, u64)> = ids
        .iter()
        .map(|id| engine.testkit_ledger_rx_tx(id))
        .collect();
    assert!(
        ledger.iter().all(|&(rx, _)| rx > 0),
        "both channels carried bytes: {ledger:?}"
    );
    ledger
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_two_channel_download_is_counted_once_across_flush_history_quit_and_restart() {
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let engine = launch(&kit).await;
    let ledger = download_all(&kit, &engine, &ids).await;

    engine.testkit_usage_tick().await;
    let first = history(&engine, StatsRange::Days7).await;
    let again = history(&engine, StatsRange::Days7).await;
    assert_eq!(first, again, "a second sample adds nothing");
    for (id, expected) in ids.iter().zip(&ledger) {
        assert_eq!(bytes_on(&first, 6, id), *expected);
        assert_eq!(
            engine.testkit_ledger_rx_tx(id),
            *expected,
            "the ledger is read, never reset"
        );
    }
    engine.shutdown_flushed().await;
    let file = usage_json(&kit);
    for (id, expected) in ids.iter().zip(&ledger) {
        assert_eq!(stored_day(&file, id, TODAY), *expected);
    }

    let restarted = launch(&kit).await;
    let after = history(&restarted, StatsRange::Days7).await;
    for (id, expected) in ids.iter().zip(&ledger) {
        assert_eq!(
            bytes_on(&after, 6, id),
            *expected,
            "a restart starts from a zero baseline"
        );
    }
    restarted.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bytes_sampled_after_local_midnight_land_on_the_new_day() {
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    kit.clock.set_now(at(TODAY, 23 * 60 + 59));
    let engine = launch(&kit).await;
    engine.testkit_ledger_record(&id, 100, 1);
    history(&engine, StatsRange::Days7).await;
    engine.testkit_ledger_record(&id, 50, 0);
    kit.clock.set_now(at(day(1), 1));
    let h = history(&engine, StatsRange::Days7).await;
    assert_eq!(h.buckets[6].start, format_date(day(1)));
    assert_eq!(bytes_on(&h, 6, &id), (50, 0));
    assert_eq!(bytes_on(&h, 5, &id), (100, 1));
    engine.shutdown();
}

async fn capped_and_stopped(engine: &Engine, id: &ChannelId) {
    let req = ChannelCapReq {
        id: id.clone(),
        cap: Some(DataCapSetting {
            cap_bytes: MIN_CAP,
            reset_day: 1,
        }),
    };
    engine.channel_set_cap(req).await.unwrap();
    engine.testkit_ledger_record(id, MIN_CAP, 7);
    engine.testkit_caps_tick().await;
    engine.testkit_usage_tick().await;
    engine.testkit_caps_save().await;
}

fn cap_state(engine: &Engine, id: &str) -> (u64, bool) {
    let channel = engine.channels().into_iter().find(|c| c.id == id).unwrap();
    let cap = channel.cap.expect("cap stays set");
    (cap.used_bytes, cap.reached)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stats_clear_empties_history_and_never_touches_caps_or_the_ledger() {
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    let engine = launch(&kit).await;
    capped_and_stopped(&engine, &id).await;
    let caps_before = std::fs::read(path(&kit, "caps.json")).unwrap();
    let cap_before = cap_state(&engine, &id);
    let ledger_before = engine.testkit_ledger_rx_tx(&id);
    assert!(
        cap_before.1 && engine.testkit_ledger_record(&id, 0, 0),
        "capped and stopped"
    );
    assert!(path(&kit, "usage.json").exists());

    engine.stats_clear().await.unwrap();
    let h = history(&engine, StatsRange::Days7).await;
    assert!(h.channels.is_empty() && h.totals.is_empty());
    assert_eq!(h.buckets.len(), 7);
    assert!(h.buckets.iter().all(|b| b.values.is_empty()));
    assert!(!path(&kit, "usage.json").exists());
    engine.testkit_caps_tick().await;
    engine.testkit_caps_save().await;
    assert_eq!(std::fs::read(path(&kit, "caps.json")).unwrap(), caps_before);
    assert_eq!(cap_state(&engine, &id), cap_before);
    assert_eq!(engine.testkit_ledger_rx_tx(&id), ledger_before);
    assert!(
        engine.testkit_ledger_record(&id, 0, 0),
        "the cap stop is unchanged"
    );

    engine.testkit_ledger_record(&id, 10, 2);
    let h = history(&engine, StatsRange::Days7).await;
    assert_eq!(
        bytes_on(&h, 6, &id),
        (10, 2),
        "only bytes after the clear count"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_adapter_keeps_its_history_and_a_renamed_one_shows_the_latest_name() {
    let kit = kit(1).await;
    let id = kit.channel_ids()[0].clone();
    let usage = json!({ "version": 1, "channels": {
        &id: { "lastName": "Old name", "days": { format_date(day(-1)): [5, 1] } },
        GHOST: { "lastName": "USB Modem", "days": { format_date(day(-2)): [9, 0] } },
    }});
    std::fs::write(path(&kit, "usage.json"), usage.to_string()).unwrap();
    let prefs =
        json!({ "version": 1, "channels": { GHOST: { "selected": true, "colorIndex": 4 } } });
    std::fs::write(path(&kit, "channels.json"), prefs.to_string()).unwrap();
    let engine = launch(&kit).await;
    let live_name = engine.channels()[0].name.clone();

    let h = history(&engine, StatsRange::Days7).await;
    let got: Vec<_> = h
        .channels
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str(), c.connected))
        .collect();
    assert_eq!(
        got,
        vec![
            (id.as_str(), live_name.as_str(), true),
            (GHOST, "USB Modem", false)
        ]
    );
    assert_eq!(
        h.channels[1].color_index, 4,
        "the channels.json slot is kept"
    );
    assert_eq!(bytes_on(&h, 4, GHOST), (9, 0));
    assert_eq!(bytes_on(&h, 5, &id), (5, 1));

    engine.testkit_usage_tick().await;
    let file = usage_json(&kit);
    assert_eq!(file["channels"][&id]["lastName"], live_name.as_str());
    assert_eq!(file["channels"][GHOST]["lastName"], "USB Modem");
    engine.shutdown();
}
