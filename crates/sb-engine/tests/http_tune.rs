//! T092 (FR-076): with auto-tune on a channel starts with a few connections, adds more while that
//! pays off and never opens more than the user's limit.
#![cfg(feature = "testkit")]

mod http_support;

use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::DownloadState;
use sb_engine::testkit::{TempDir, Testkit};

const START: usize = 4;
/// One step of two would pass it.
const LIMIT: u8 = 5;
const PER_CONNECTION: u64 = 256 * KIB as u64;
/// Shorter than the first baseline (5 s).
const BEFORE_FIRST_STEP: Duration = Duration::from_secs(3);

/// Most connections the server saw at once until `done`.
async fn peak_until(kit: &Testkit, mut done: impl FnMut() -> bool) -> usize {
    let deadline = Instant::now() + LONG;
    let mut peak = 0;
    while !done() {
        assert!(Instant::now() < deadline, "not reached within {LONG:?}");
        peak = peak.max(kit.server.transfers());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    peak
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn starts_at_four_connections_and_stays_within_the_limit() {
    let kit = kit(1).await;
    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(PER_CONNECTION));
    let mut config = kit.config();
    config.defaults.connections_per_channel = LIMIT;
    config.defaults.auto_tune_connections = true;
    let engine = engine(&kit, config).await;
    let save = TempDir::new("tune");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || kit.server.transfers() == START).await;

    let first_step = Instant::now() + BEFORE_FIRST_STEP;
    assert_eq!(
        peak_until(&kit, || Instant::now() >= first_step).await,
        START
    );
    let limit = usize::from(LIMIT);
    peak_until(&kit, || kit.server.transfers() >= limit).await;

    kit.server.set_throttle(None);
    let completed = wait_state(&kit, &item.id, DownloadState::Completed, LONG);
    tokio::pin!(completed);
    let mut peak = limit;
    let done = loop {
        tokio::select! {
            done = &mut completed => break done,
            () = tokio::time::sleep(Duration::from_millis(5)) => peak = peak.max(kit.server.transfers()),
        }
    };
    assert_eq!(peak, limit);
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}
