//! `usage.json` load outcomes (SEC-T049 M1 for statistics): corrupt → quarantined + empty history,
//! unreadable → frozen, and the 60 s flush never overwrites it until `stats_clear`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use sb_core::api::{StatsHistoryReq, StatsRange};

use crate::engine::Engine;
use crate::testkit::Testkit;

const ID: &str = "{00000000-0000-4000-8000-000000000001}";
/// One byte over the store's 4 MiB read cap.
const OVERSIZED: usize = 4 * 1024 * 1024 + 1;

fn file(kit: &Testkit) -> PathBuf {
    kit.data_dir.path().join("usage.json")
}

/// Testkit whose data dir holds `body` as usage.json, and an engine loaded from it (not started).
async fn engine_with(body: &[u8]) -> (Testkit, Arc<Engine>) {
    let kit = Testkit::start(0).await.unwrap();
    fs::write(file(&kit), body).unwrap();
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    (kit, engine)
}

/// Ledger growth on `ID`, then the ticker's sample + flush.
async fn count_and_flush(engine: &Engine) {
    engine.ledger.record(ID, 1_000, 10);
    engine.usage_tick().await;
}

#[tokio::test]
async fn a_corrupt_usage_file_is_quarantined_and_history_starts_empty() {
    // A day that does not exist; rejected with or without R2 strictness, so the test reverts cleanly.
    let bad_date = format!(
        r#"{{"version":1,"channels":{{"{ID}":{{"lastName":"Wi-Fi","days":{{"2027-02-29":[5,1]}}}}}}}}"#
    );
    for body in [b"{not json".as_slice(), bad_date.as_bytes()] {
        let (kit, engine) = engine_with(body).await;
        let req = StatsHistoryReq {
            range: StatsRange::Months12,
        };
        let history = engine.stats_history(req).await.unwrap();
        assert!(history.channels.is_empty() && history.totals.is_empty());
        assert!(!file(&kit).exists());
        let moved = kit.data_dir.path().join("usage.json.corrupt");
        assert_eq!(fs::read(moved).unwrap(), body);
    }
}

#[tokio::test]
async fn an_unreadable_usage_file_is_never_flushed_over_until_stats_clear() {
    let body = vec![b' '; OVERSIZED];
    let (kit, engine) = engine_with(&body).await;
    count_and_flush(&engine).await;
    count_and_flush(&engine).await;
    // Not assert_eq: a failure would print 4 MiB.
    assert!(
        fs::read(file(&kit)).unwrap() == body,
        "usage.json overwritten"
    );
    assert!(engine.store.usage_frozen());

    // Control: once `stats_clear` lifts the freeze, the same flush writes the file.
    engine.stats_clear().await.unwrap();
    assert!(!engine.store.usage_frozen());
    count_and_flush(&engine).await;
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(file(&kit)).unwrap()).unwrap();
    assert!(stored["channels"][ID]["days"].is_object());
}
