//! T029 acceptance: bulk remove deletes partial files of unfinished items only, decides on the
//! engine's state at removal (never a UI snapshot), processes each id once, limits `ids`.
#![cfg(feature = "testkit")]

mod http_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use http_support::*;
use sb_core::api::{
    AddSource, AppError, BulkAction, BulkResult, DownloadAddReq, DownloadBulkReq, DownloadState,
    DownloadSummary, ErrorCode,
};
use sb_engine::Engine;
use sb_engine::platform::EngineEvent;
use sb_engine::store::DownloadRecord;
use sb_engine::testkit::{TempDir, Testkit};

const UNKNOWN: &str = "00000000-0000-4000-8000-0000000000ff";

/// A stored HTTP item in `state`; `completed_at` marks one that finished once.
struct Stored {
    id: String,
    name: &'static str,
    state: DownloadState,
    completed_at: Option<i64>,
}

fn stored(n: u8, name: &'static str, state: DownloadState, completed_at: Option<i64>) -> Stored {
    let id = format!("00000000-0000-4000-8000-0000000000{n:02x}");
    Stored {
        id,
        name,
        state,
        completed_at,
    }
}

fn part(save: &Path, name: &str) -> PathBuf {
    save.join(format!("{name}.sbpart"))
}

/// Writes the item's part and final file into `save` and its record into the store (via serde,
/// so fields added later with defaults keep this test compiling).
async fn store_item(engine: &Engine, save: &Path, item: &Stored) {
    std::fs::write(part(save, item.name), b"partial").unwrap();
    std::fs::write(save.join(item.name), b"finished").unwrap();
    let rec: DownloadRecord = serde_json::from_value(serde_json::json!({
        "version": 1, "id": item.id, "kind": "http", "url": "http://127.0.0.1:9/x",
        "fileName": item.name, "saveDir": save.to_string_lossy(),
        "partPath": part(save, item.name).to_string_lossy(), "state": item.state,
        "doneRanges": [], "channelIds": [], "addedAt": 1, "completedAt": item.completed_at,
    }))
    .unwrap();
    engine.store().save_download(&rec).await.unwrap();
}

/// An engine (not started) with `items` stored in `save`.
async fn engine_with(kit: &Testkit, save: &Path, items: &[&Stored]) -> Arc<Engine> {
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    for item in items {
        store_item(&engine, save, item).await;
    }
    engine.start();
    engine
}

async fn bulk(engine: &Arc<Engine>, action: BulkAction, ids: &[&str]) -> BulkResult {
    let ids = ids.iter().map(|id| (*id).to_owned()).collect();
    engine
        .download_bulk(DownloadBulkReq { ids, action })
        .await
        .unwrap()
}

fn removed_events(kit: &Testkit, id: &str) -> usize {
    let events = kit.sink.events();
    let is_it = |e: &EngineEvent| matches!(e, EngineEvent::DownloadRemoved(r) if r.id == id);
    events.iter().filter(|(_, e)| is_it(e)).count()
}

/// A live item on a throttled server, waited for until it downloads.
async fn downloading(engine: &Arc<Engine>, kit: &Testkit, save: &Path) -> DownloadSummary {
    kit.server.set_file(data(4 * MIB));
    kit.server.set_throttle(Some(64 * KIB as u64));
    wait_until(LONG, || !engine.channels().is_empty()).await;
    let item = add(engine, kit, &kit.server.file_url(), save).await;
    wait_state(kit, &item.id, DownloadState::Downloading, LONG).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bulk_remove_deletes_partial_files_and_keeps_finished_ones() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-save");
    let paused = stored(1, "paused.bin", DownloadState::Paused, None);
    let done = stored(2, "done.bin", DownloadState::Completed, Some(5));
    let checking = stored(3, "checking.bin", DownloadState::Checking, Some(5));
    let reopened = stored(4, "reopened.bin", DownloadState::Paused, Some(5));
    let items = [&paused, &done, &checking, &reopened];
    let engine = engine_with(&kit, save.path(), &items).await;
    let live = downloading(&engine, &kit, save.path()).await;
    assert!(part(save.path(), &live.name).exists());

    let mut ids = vec![live.id.as_str()];
    ids.extend(items.iter().map(|i| i.id.as_str()));
    let result = bulk(&engine, BulkAction::Remove, &ids).await;

    assert_eq!((result.done, result.skipped), (5, 0));
    assert!(result.failed.is_empty(), "{:?}", result.failed);
    assert!(
        !part(save.path(), &live.name).exists(),
        "downloading part kept"
    );
    assert!(!part(save.path(), paused.name).exists(), "paused part kept");
    for kept in [&done, &checking, &reopened] {
        assert!(
            save.path().join(kept.name).exists(),
            "{} deleted",
            kept.name
        );
        assert!(
            part(save.path(), kept.name).exists(),
            "{} part deleted",
            kept.name
        );
    }
    assert!(ids.iter().all(|id| removed_events(&kit, id) == 1));
    assert!(engine.downloads().await.is_empty());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_that_completed_after_selection_keeps_its_file() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-late");
    let engine = engine_with(&kit, save.path(), &[]).await;
    // The UI saw `downloading`; the item finishes before the bulk call reaches it.
    let seen = downloading(&engine, &kit, save.path()).await;
    kit.server.set_throttle(None);
    wait_state(&kit, &seen.id, DownloadState::Completed, LONG).await;

    let result = bulk(&engine, BulkAction::Remove, &[seen.id.as_str()]).await;

    assert_eq!(result.done, 1);
    assert!(
        save.path().join(&seen.name).exists(),
        "completed file deleted"
    );
    assert_eq!(removed_events(&kit, &seen.id), 1);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeated_ids_run_once_and_unknown_ids_fail() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-dup");
    let a = stored(1, "a.bin", DownloadState::Paused, None);
    let b = stored(2, "b.bin", DownloadState::Error, None);
    let engine = engine_with(&kit, save.path(), &[&a, &b]).await;

    let ids = [a.id.as_str(), a.id.as_str(), b.id.as_str(), UNKNOWN];
    let result = bulk(&engine, BulkAction::Remove, &ids).await;

    assert_eq!((result.done, result.skipped), (2, 0));
    assert_eq!(result.failed.len(), 1);
    assert_eq!(result.failed[0].id, UNKNOWN);
    assert_eq!(result.failed[0].error.code, ErrorCode::NotFound);
    assert_eq!(removed_events(&kit, &a.id), 1);
    assert!(
        !part(save.path(), b.name).exists(),
        "error item's part kept"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_skips_items_it_does_not_apply_to() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-skip");
    let a = stored(1, "a.bin", DownloadState::Paused, None);
    let c = stored(2, "c.bin", DownloadState::Completed, Some(5));
    let engine = engine_with(&kit, save.path(), &[&a, &c]).await;

    let result = bulk(&engine, BulkAction::Pause, &[a.id.as_str(), c.id.as_str()]).await;

    assert_eq!((result.done, result.skipped), (0, 2));
    assert!(result.failed.is_empty());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ids_are_limited_deduplicated_and_requests_carry_no_delete_flag() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-limit");
    let a = stored(1, "a.bin", DownloadState::Paused, None);
    let engine = engine_with(&kit, save.path(), &[&a]).await;

    let too_many = vec![a.id.clone(); 10_001];
    let req = DownloadBulkReq {
        ids: too_many,
        action: BulkAction::Remove,
    };
    let err = engine.download_bulk(req).await.unwrap_err();
    assert_eq!(err, AppError::invalid_input("ids"));
    assert!(engine.downloads().await.iter().any(|s| s.id == a.id));

    let max: Vec<&str> = vec![a.id.as_str(); 10_000];
    let result = bulk(&engine, BulkAction::Remove, &max).await;
    assert_eq!((result.done, result.failed.len()), (1, 0));

    let extra = serde_json::json!({"ids": [a.id], "action": "remove", "deleteFiles": true});
    assert!(serde_json::from_value::<DownloadBulkReq>(extra).is_err());
    engine.shutdown();
}

fn bstr(out: &mut Vec<u8>, s: &[u8]) {
    out.extend(s.len().to_string().as_bytes());
    out.push(b':');
    out.extend(s);
}

/// Synthetic `.torrent`: folder `name` holding one 20000-byte `data.bin`, no trackers.
fn folder_torrent(name: &str) -> Vec<u8> {
    let mut info = b"d5:filesld6:lengthi20000e4:pathl8:data.bineee".to_vec();
    bstr(&mut info, b"name");
    bstr(&mut info, name.as_bytes());
    info.extend(b"12:piece lengthi16384e");
    bstr(&mut info, b"pieces");
    bstr(&mut info, &[0x33; 40]);
    info.push(b'e');
    let mut out = b"d4:info".to_vec();
    out.extend(info);
    out.push(b'e');
    out
}

/// Adds the torrent into `save` and returns its id once librqbit created its file.
async fn torrent_item(engine: &Arc<Engine>, kit: &Testkit, save: &Path, name: &str) -> String {
    let meta = engine
        .torrent_inspect_bytes(&folder_torrent(name))
        .await
        .unwrap();
    let req = DownloadAddReq {
        source: AddSource::Torrent {
            token: meta.token,
            file_indexes: vec![0],
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    let id = engine.download_add(req).await.unwrap().id;
    let data = save.join(name).join("data.bin");
    wait_until(LONG, || data.exists()).await;
    id
}

/// SEC-T029-T031 M1: the delete decision reads the record taken out under the lock, so a torrent
/// that finished between the UI's selection and the bulk call keeps its files.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_torrent_that_finished_after_selection_keeps_its_files() {
    let kit = kit(1).await;
    let save = TempDir::new("bulk-torrent");
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    engine.set_torrent_dht(false);
    engine.start();
    let finished = torrent_item(&engine, &kit, save.path(), "Finished Set").await;
    let partial = torrent_item(&engine, &kit, save.path(), "Partial Set").await;
    // The UI selected both while downloading; one completes before the bulk call.
    engine.torrent_finish_now(&finished).await.unwrap();

    let result = bulk(&engine, BulkAction::Remove, &[&finished, &partial]).await;

    assert_eq!((result.done, result.failed.len()), (2, 0));
    let kept = save.path().join("Finished Set").join("data.bin");
    assert!(kept.exists(), "finished files deleted");
    assert!(
        !save.path().join("Partial Set").exists(),
        "unfinished data kept"
    );
    assert!(engine.downloads().await.is_empty());
    engine.shutdown();
}
