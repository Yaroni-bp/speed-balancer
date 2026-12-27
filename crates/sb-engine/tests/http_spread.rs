//! T093 (FR-075): connections spread over the addresses of the host. A bad address is dropped, an
//! unsafe one is never dialed, and the download goes on over the others.
#![cfg(feature = "testkit")]

mod http_support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use http_support::*;
use sb_core::api::DownloadState;
use sb_engine::Engine;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{ServeMode, TempDir, TestServer, Testkit};

const HOST: &str = "files.test";
const CONNECTIONS: u8 = 4;
/// Slow enough that every connection is open at once.
const PER_CONNECTION: u64 = 512 * KIB as u64;
const SOON: Duration = Duration::from_secs(10);

const FIRST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const SECOND: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 101));
const THIRD: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 102));
const LINK_LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1));

async fn spreading_engine(kit: &Testkit) -> Arc<Engine> {
    let mut config = kit.config();
    config.defaults.connections_per_channel = CONNECTIONS;
    config.defaults.spread_over_servers = true;
    engine(kit, config).await
}

/// A server of the same host with another file of the same size, so only its validators tell.
async fn stale_server(kit: &Testkit, ip: IpAddr, mode: ServeMode) -> TestServer {
    let server = kit.server_at(ip).await.unwrap();
    // The second version: its ETag and date differ from the main server's first one.
    server.set_file(Vec::new());
    server.set_file(vec![0; 16 * MIB]);
    server.set_mode(mode);
    server
}

/// Each start of a run commits one `Downloading` summary.
fn runs(kit: &Testkit, id: &str) -> usize {
    let events = kit.sink.events();
    let started = events.iter().filter(|(_, e)| {
        matches!(e, EngineEvent::DownloadChanged(s)
            if s.id == id && s.state == DownloadState::Downloading)
    });
    started.count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn addresses_with_another_file_are_dropped_without_a_restart() {
    let kit = kit(1).await;
    let source = data(16 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(PER_CONNECTION * 4));
    let answers_200 = stale_server(&kit, SECOND, ServeMode::Normal).await;
    let answers_206 = stale_server(&kit, THIRD, ServeMode::IgnoresIfRange).await;
    kit.net.set_host(HOST, &[FIRST, SECOND, THIRD]);
    let engine = spreading_engine(&kit).await;
    let save = TempDir::new("spread-stale");
    let item = add(&engine, &kit, &kit.server.file_url_on(HOST), save.path()).await;

    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    assert_eq!(runs(&kit, &item.id), 1);
    for stale in [&answers_200, &answers_206] {
        let asked = stale.file_connections();
        assert!((1..=usize::from(CONNECTIONS)).contains(&asked), "{asked}");
    }
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unsafe_resolved_address_is_never_dialed() {
    let kit = kit(1).await;
    let source = data(8 * MIB);
    let second = kit.server_at(SECOND).await.unwrap();
    for server in [&kit.server, &second] {
        server.set_file(source.clone());
        server.set_throttle(Some(PER_CONNECTION));
    }
    kit.net.set_host(HOST, &[LINK_LOCAL, FIRST, SECOND]);
    let engine = spreading_engine(&kit).await;
    let save = TempDir::new("spread-unsafe");
    let item = add(&engine, &kit, &kit.server.file_url_on(HOST), save.path()).await;

    let half = usize::from(CONNECTIONS) / 2;
    let spread = || kit.server.transfers() == half && second.transfers() == half;
    wait_until(SOON, spread).await;
    for server in [&kit.server, &second] {
        server.set_throttle(None);
    }
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    assert_eq!(kit.net.dials_to(LINK_LOCAL), 0);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusing_address_costs_neither_the_channel_nor_a_connection() {
    let kit = kit(1).await;
    let source = data(16 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(PER_CONNECTION));
    // Nothing listens on the second address.
    kit.net.set_host(HOST, &[FIRST, SECOND]);
    let engine = spreading_engine(&kit).await;
    let save = TempDir::new("spread-refused");
    let item = add(&engine, &kit, &kit.server.file_url_on(HOST), save.path()).await;

    let all = usize::from(CONNECTIONS);
    wait_until(SOON, || kit.server.transfers() == all).await;
    assert!(kit.net.dials_to(SECOND) > 0);
    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}
