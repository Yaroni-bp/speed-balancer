//! T007 acceptance with testkit: channel discovery, disconnect/return, health timing, metered default,
//! selection persistence, same router, corrupt settings and the stats ticker.
#![cfg(feature = "testkit")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use http_body_util::BodyExt;
use hyper::header::HeaderMap;
use sb_core::api::{Channel, ChannelHealth, ChannelSelectReq, Settings, StatsTick};
use sb_engine::net::client_for;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{Testkit, fast_timing};
use sb_engine::{Engine, Timing};

async fn kit(channels: u8) -> Testkit {
    Testkit::start(channels).await.unwrap()
}

async fn engine(kit: &Testkit, timing: Timing) -> Arc<Engine> {
    let engine = Engine::new(kit.platform(), kit.config().with_timing(timing))
        .await
        .unwrap();
    engine.start();
    engine
}

/// Polls `engine.channels()` until `pred` holds; panics with the last state after `within`.
async fn wait_channels(
    engine: &Engine,
    within: Duration,
    pred: impl Fn(&[Channel]) -> bool,
) -> Vec<Channel> {
    let deadline = Instant::now() + within;
    loop {
        let channels = engine.channels();
        if pred(&channels) {
            return channels;
        }
        assert!(
            Instant::now() < deadline,
            "timed out; channels: {channels:#?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn find<'a>(channels: &'a [Channel], id: &str) -> &'a Channel {
    channels.iter().find(|c| c.id == id).unwrap()
}

fn all_ok(channels: &[Channel], n: usize) -> bool {
    channels.len() == n && channels.iter().all(|c| c.health == ChannelHealth::Ok)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adapters_appear_within_3s_and_metered_ones_start_unselected() {
    let kit = kit(3).await;
    let ids = kit.channel_ids();
    kit.net.set_metered(&ids[2], true);
    let engine = engine(&kit, Timing::default()).await;
    let channels = wait_channels(&engine, Duration::from_secs(3), |c| c.len() == 3).await;
    assert!(find(&channels, &ids[0]).selected && find(&channels, &ids[1]).selected);
    let metered = find(&channels, &ids[2]);
    assert!(metered.metered && !metered.selected);
    let mut colors: Vec<u8> = channels.iter().map(|c| c.color_index).collect();
    colors.sort_unstable();
    assert_eq!(colors, vec![0, 1, 2]);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn killed_channel_disconnects_within_5s_and_returns_with_its_selection() {
    let kit = kit(2).await;
    let id = kit.channel_ids()[1].clone();
    let engine = engine(&kit, Timing::default()).await;
    wait_channels(&engine, Duration::from_secs(3), |c| c.len() == 2).await;
    let req = ChannelSelectReq {
        id: id.clone(),
        selected: false,
    };
    engine.select_channel(req).await.unwrap();
    kit.net.kill(&id);
    wait_channels(&engine, Duration::from_secs(5), |c| {
        find(c, &id).health == ChannelHealth::Disconnected
    })
    .await;
    kit.net.revive(&id);
    let back = wait_channels(&engine, Duration::from_secs(5), |c| {
        find(c, &id).health == ChannelHealth::Ok
    })
    .await;
    assert!(
        !find(&back, &id).selected,
        "selection kept across the outage"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_runs_on_the_slow_interval_when_up_and_fast_when_down() {
    assert_eq!(
        (Timing::default().health, Timing::default().health_down),
        (Duration::from_secs(15), Duration::from_secs(4))
    );
    let kit = kit(2).await;
    let ids = kit.channel_ids();
    let timing = fast_timing();
    let engine = engine(&kit, timing).await;
    wait_channels(&engine, Duration::from_secs(3), |c| all_ok(c, 2)).await;
    kit.net.set_internet(&ids[1], false);
    wait_channels(&engine, timing.health * 2, |c| {
        find(c, &ids[1]).health == ChannelHealth::NoInternet
    })
    .await;
    let start = Instant::now();
    let window = timing.health * 2;
    tokio::time::sleep(window).await;
    let hits = |id: &str| {
        let src = kit.net.source_ip(id).unwrap();
        kit.ledger
            .trace_hits(src)
            .into_iter()
            .filter(|t| *t >= start)
            .count()
    };
    // Up: one probe per `health` (2 in the window ± 1); down: one per `health_down` (7 in the window).
    let (up, down) = (hits(&ids[0]), hits(&ids[1]));
    assert!((1..=3).contains(&up), "up channel probed {up} times");
    assert!(down >= 5, "down channel probed only {down} times");
    assert_eq!(find(&engine.channels(), &ids[0]).health, ChannelHealth::Ok);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn channels_with_the_same_public_ip_share_a_router() {
    let kit = kit(3).await;
    let ids = kit.channel_ids();
    let shared_ip = "198.51.100.1".parse().unwrap();
    kit.net.set_public_ip(&ids[1], shared_ip);
    let engine = engine(&kit, fast_timing()).await;
    let channels = wait_channels(&engine, Duration::from_secs(3), |c| all_ok(c, 3)).await;
    assert_eq!(
        find(&channels, &ids[0]).same_router_as,
        vec![ids[1].clone()]
    );
    assert_eq!(
        find(&channels, &ids[1]).same_router_as,
        vec![ids[0].clone()]
    );
    assert!(find(&channels, &ids[2]).same_router_as.is_empty());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selection_survives_an_engine_restart() {
    let kit = kit(2).await;
    let id = kit.channel_ids()[0].clone();
    let first = engine(&kit, Timing::default()).await;
    wait_channels(&first, Duration::from_secs(3), |c| c.len() == 2).await;
    let req = ChannelSelectReq {
        id: id.clone(),
        selected: false,
    };
    assert!(!first.select_channel(req).await.unwrap().selected);
    first.shutdown();
    drop(first);
    let second = engine(&kit, Timing::default()).await;
    let channels = wait_channels(&second, Duration::from_secs(3), |c| c.len() == 2).await;
    assert!(!find(&channels, &id).selected);
    assert!(kit.data_dir.path().join("channels.json").exists());
    second.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn corrupt_settings_are_renamed_and_defaults_load() {
    let kit = kit(1).await;
    let dir = kit.data_dir.path();
    std::fs::write(dir.join("settings.json"), b"{\"version\":1,").unwrap();
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    assert_eq!(engine.settings(), Settings::default());
    assert!(engine.combining(), "first-run default: combining on");
    assert!(dir.join("settings.json.corrupt").exists());
    assert!(!dir.join("settings.json").exists());
}

fn ticks(kit: &Testkit, after: Instant) -> Vec<(Instant, StatsTick)> {
    kit.sink
        .events()
        .into_iter()
        .filter(|(t, _)| *t >= after)
        .filter_map(|(t, e)| match e {
            EngineEvent::StatsTick(tick) => Some((t, tick)),
            _ => None,
        })
        .collect()
}

/// 600 KiB at 200 KiB/s over `id`: about 3 s of traffic.
async fn download_throttled(kit: &Testkit, engine: &Engine, id: &str) {
    kit.server.set_file(vec![7u8; 600 * 1024]);
    kit.server.set_throttle(Some(200 * 1024));
    let client = client_for(engine.dialer(), id.to_owned());
    let response = client
        .get(&kit.server.file_url(), HeaderMap::new())
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.len(), 600 * 1024);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_stats_tick_per_second_while_traffic_flows_then_one_zero_tick() {
    let kit = kit(2).await;
    let id = kit.channel_ids()[0].clone();
    // Health traffic would count as movement: probe once, then not again during the test.
    let timing = Timing {
        health: Duration::from_secs(120),
        ..Timing::default()
    };
    let engine = engine(&kit, timing).await;
    wait_channels(&engine, Duration::from_secs(3), |c| all_ok(c, 2)).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let start = Instant::now();
    download_throttled(&kit, &engine, &id).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let ticks = ticks(&kit, start);
    let (last_at, last) = ticks.last().unwrap();
    assert_eq!(last.total_bps, 0, "ends with a zero tick");
    assert_eq!(ticks.iter().filter(|(_, t)| t.total_bps == 0).count(), 1);
    assert!(
        last_at.elapsed() > Duration::from_millis(1_500),
        "no ticks after the zero tick"
    );
    assert!(ticks.len() >= 4, "only {} ticks", ticks.len());
    for pair in ticks.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        assert!(
            gap > Duration::from_millis(800) && gap < Duration::from_millis(1_200),
            "gap {gap:?}"
        );
    }
    let received = ticks[ticks.len() - 2]
        .1
        .channels
        .iter()
        .find(|c| c.id == id)
        .unwrap()
        .rx_bytes;
    assert!(received >= 600 * 1024, "rxBytes {received}");
    engine.shutdown();
}
