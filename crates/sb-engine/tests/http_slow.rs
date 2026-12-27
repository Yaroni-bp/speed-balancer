//! T091 (FR-079): a connection much slower than the others on its channel is replaced in place: no
//! received byte is lost and the server never sees more connections than the limit.
#![cfg(feature = "testkit")]

mod http_support;

use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::DownloadState;
use sb_engine::testkit::{TempDir, Testkit};

const CONNECTIONS: u8 = 4;
/// The link probe and the probe at the start of the run each open their own connection.
const PROBES: usize = 2;
const FAST: u64 = 256 * KIB as u64;
const SLOW: u64 = 16 * KIB as u64;
/// Minimum age (15 s) plus sampling. Work is still queued then, so no split or hedge can redial.
const REPLACED_WITHIN: Duration = Duration::from_secs(22);
const SETTLE: Duration = Duration::from_secs(1);

/// Most connections the server saw at once until `done`.
async fn peak_until(kit: &Testkit, within: Duration, mut done: impl FnMut() -> bool) -> usize {
    let deadline = Instant::now() + within;
    let mut peak = 0;
    while !done() {
        assert!(Instant::now() < deadline, "not replaced within {within:?}");
        peak = peak.max(kit.server.transfers());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    peak
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_slow_connection_is_replaced_without_losing_bytes_or_exceeding_the_limit() {
    let kit = kit(1).await;
    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(FAST));
    kit.server.set_connection_throttle(PROBES + 1, SLOW);
    let mut config = kit.config();
    config.defaults.connections_per_channel = CONNECTIONS;
    let engine = engine(&kit, config).await;
    let save = TempDir::new("slow");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let limit = usize::from(CONNECTIONS);
    wait_until(LONG, || kit.server.transfers() == limit).await;
    let opened = kit.server.file_connections();
    assert_eq!(opened, PROBES + limit);

    let replaced = || kit.server.file_connections() > opened;
    let before = peak_until(&kit, REPLACED_WITHIN, replaced).await;
    let settled = Instant::now() + SETTLE;
    let after = peak_until(&kit, SETTLE * 2, || Instant::now() >= settled).await;
    assert_eq!(before.max(after), limit);
    assert_eq!(kit.server.file_connections(), opened + 1);

    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}
