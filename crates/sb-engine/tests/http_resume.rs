//! T008 resume integrity: pause → restart → resume from saved ranges; a changed file restarts with
//! a notice; a 200 or shifted Content-Range on a ranged request never writes its bytes.
#![cfg(feature = "testkit")]

mod http_support;

use std::path::Path;
use std::time::Duration;

use http_support::*;
use sb_core::api::{DownloadNotice, DownloadState, DownloadSummary, ErrorCode};
use sb_engine::testkit::{TempDir, Testkit};

/// The planner's block for a 32 MiB file is 512 KiB; one block of slack plus probe/health bytes.
const SLACK: u64 = 2 * MIB as u64;

/// First engine: downloads at least 8 MiB, pauses, shuts down; returns the paused item.
async fn download_then_pause(kit: &Testkit, save: &Path) -> DownloadSummary {
    let first = engine(kit, kit.config()).await;
    let item = add(&first, kit, &kit.server.file_url(), save).await;
    wait_until_async(LONG, || async {
        listed(&first, &item.id).await.done_bytes >= 8 * MIB as u64
    })
    .await;
    let paused = pause(&first, &item.id).await;
    assert_eq!(paused.state, DownloadState::Paused);
    first.shutdown();
    paused
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_restart_resume_continues_from_saved_ranges() {
    let kit = kit(2).await;
    let size = 32 * MIB;
    let source = data(size);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(512 * KIB as u64));
    let save = TempDir::new("resume");
    let paused = download_then_pause(&kit, save.path()).await;
    assert!(save.path().join(format!("{}.sbpart", paused.name)).exists());

    // Let aborted server writes settle before counting.
    tokio::time::sleep(Duration::from_millis(300)).await;
    kit.server.set_throttle(None);
    let before = rx_total(&kit);
    let second = engine(&kit, kit.config()).await;
    let listed_again = listed(&second, &paused.id).await;
    assert_eq!(
        (listed_again.state, listed_again.done_bytes),
        (DownloadState::Paused, paused.done_bytes)
    );
    resume(&second, &paused.id).await;
    let done = wait_state(&kit, &paused.id, DownloadState::Completed, LONG).await;
    let fetched = rx_total(&kit) - before;
    let remaining = size as u64 - paused.done_bytes;
    assert!(
        fetched < remaining + SLACK,
        "fetched {fetched}, remaining {remaining}"
    );
    assert_eq!(done.notice, None);
    assert_same_file(&save.path().join(&done.name), &source);
    second.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_etag_on_resume_restarts_from_zero_with_a_notice() {
    let kit = kit(1).await;
    let old = data(8 * MIB);
    kit.server.set_file(old.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("etag");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until_async(LONG, || async {
        listed(&engine, &item.id).await.done_bytes > 0
    })
    .await;
    pause(&engine, &item.id).await;
    let new: Vec<u8> = old.iter().map(|b| b.wrapping_add(1)).collect();
    kit.server.set_file(new.clone());
    kit.server.set_throttle(None);
    resume(&engine, &item.id).await;
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(done.notice, Some(DownloadNotice::RemoteChangedRestarted));
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&new)
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_changed_mid_download_restarts_instead_of_mixing_versions() {
    let kit = kit(2).await;
    let old = data(8 * MIB);
    kit.server.set_file(old.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("midchange");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || rx_total(&kit) > 2 * MIB as u64).await;
    // Stale If-Range → the server answers 200 with the whole new file.
    let new: Vec<u8> = old.iter().map(|b| b ^ 0x5a).collect();
    kit.server.set_file(new.clone());
    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(done.notice, Some(DownloadNotice::RemoteChangedRestarted));
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&new)
    );
    engine.shutdown();
}

const ODD_SIZE: usize = MIB;

/// Answers the 1-byte probe correctly, then misbehaves on every other ranged request.
fn odd_server_reply(req: &Req) -> Reply {
    let head = |status: &str, extra: &str| {
        format!("HTTP/1.1 {status}\r\nETag: \"v1\"\r\nAccept-Ranges: bytes{extra}")
    };
    if req.range.as_deref() == Some("bytes=0-0") {
        let extra = format!("\r\nContent-Range: bytes 0-0/{ODD_SIZE}");
        return Reply::Send(head("206 Partial Content", &extra), vec![0xAA]);
    }
    let Some((a, b)) = req
        .range
        .as_deref()
        .and_then(|r| r.strip_prefix("bytes=")?.split_once('-'))
    else {
        return Reply::Send(head("200 OK", ""), vec![0xAA; ODD_SIZE]);
    };
    let (start, end): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
    match req.path.as_str() {
        "/shifted" => {
            let extra = format!(
                "\r\nContent-Range: bytes {}-{}/{ODD_SIZE}",
                start + 1,
                end + 1
            );
            Reply::Send(
                head("206 Partial Content", &extra),
                vec![0xBB; end - start + 1],
            )
        }
        _ => Reply::Send(head("200 OK", ""), vec![0xCC; ODD_SIZE]),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_200_or_shifted_range_answer_never_writes_its_bytes() {
    let kit = kit(1).await;
    let server = Scripted::start(odd_server_reply).await;
    let engine = engine(&kit, kit.config()).await;
    for path in ["/shifted", "/ignores-ranges"] {
        let save = TempDir::new("odd");
        let item = add(&engine, &kit, &server.url(path), save.path()).await;
        let failed = wait_state(&kit, &item.id, DownloadState::Error, LONG).await;
        assert_eq!(failed.error.unwrap().code, ErrorCode::HttpStatus, "{path}");
        assert_eq!(failed.done_bytes, 0, "{path}");
        let part = std::fs::read(save.path().join(format!("{}.sbpart", failed.name))).unwrap();
        assert_eq!(part.len(), ODD_SIZE, "{path}");
        assert!(
            part.iter().all(|b| *b == 0),
            "{path}: bytes of a rejected answer were written"
        );
    }
    engine.shutdown();
}
