//! T008 acceptance: multi-channel integrity, channel loss, no-overwrite finish, deleteFiles
//! containment, redirect/probe limits, queue limit, combining off, 429 back-off, kept partial data.
#![cfg(feature = "testkit")]

mod http_support;

use std::path::Path;
use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::{
    AppError, DownloadIdReq, DownloadKind, DownloadNotice, DownloadOpenReq, DownloadState,
    ErrorCode, OpenTarget, ParamValue, SingleChannelReason,
};
use sb_engine::Engine;
use sb_engine::store::{DownloadRecord, STORE_VERSION, ValidatorsRecord};
use sb_engine::testkit::{ServeMode, TempDir};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_channels_64mib_hash_equal_both_carry_bytes_and_get_motw() {
    let kit = kit(2).await;
    let source = data(64 * MIB);
    kit.server.set_file(source.clone());
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("dl64");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    assert_eq!(item.state, DownloadState::Queued);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    let path = save.path().join(&done.name);
    assert_eq!(sha(&std::fs::read(&path).unwrap()), sha(&source));
    for channel in 0..2 {
        assert!(
            rx(&kit, channel) > 4 * MIB as u64,
            "channel {channel} carried too little"
        );
    }
    // Marked on the part before the rename; the stream moves with the file.
    let part = save.path().join(format!("{}.sbpart", item.name));
    assert_eq!(kit.shell.marked(), vec![part]);
    assert!(kit.net.sparse_marks() >= 1);
    assert!(!save.path().join(format!("{}.sbpart", done.name)).exists());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn killing_one_channel_midway_still_yields_an_identical_file() {
    let kit = kit(2).await;
    let source = data(16 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(MIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("kill");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || rx_total(&kit) >= 8 * MIB as u64).await;
    kit.net.kill(&kit.channel_ids()[1]);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    let file = std::fs::read(save.path().join(&done.name)).unwrap();
    assert_eq!(sha(&file), sha(&source));
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_existing_name_gets_a_suffix_and_is_never_replaced() {
    let kit = kit(1).await;
    let source = data(4 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(512 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("names");
    std::fs::write(save.path().join("file.bin"), b"keep me").unwrap();
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    assert_eq!(item.name, "file (1).bin");
    // Someone takes the reserved name while the download runs: the finish must not replace it.
    std::fs::write(save.path().join("file (1).bin"), b"late").unwrap();
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(done.name, "file (1) (1).bin");
    assert_eq!(
        std::fs::read(save.path().join("file.bin")).unwrap(),
        b"keep me"
    );
    assert_eq!(
        std::fs::read(save.path().join("file (1).bin")).unwrap(),
        b"late"
    );
    let file = std::fs::read(save.path().join("file (1) (1).bin")).unwrap();
    assert_eq!(sha(&file), sha(&source));
    engine.shutdown();
}

/// A stored item whose paths may have been tampered with; `named` = (fileName, state).
fn record(id: &str, save_dir: &Path, part: &Path, named: (&str, DownloadState)) -> DownloadRecord {
    let (file_name, state) = named;
    DownloadRecord {
        version: STORE_VERSION,
        id: id.to_owned(),
        kind: DownloadKind::Http,
        url: "http://127.0.0.1:9/x".to_owned(),
        final_url: None,
        file_name: file_name.to_owned(),
        save_dir: save_dir.to_string_lossy().into_owned(),
        part_path: part.to_string_lossy().into_owned(),
        size_bytes: Some(10),
        validators: ValidatorsRecord::default(),
        state,
        done_ranges: Vec::new(),
        channel_ids: Vec::new(),
        single_channel_reason: None,
        notice: None,
        error: None,
        torrent: None,
        added_at: 1,
        completed_at: None,
        file_id: None,
        wait_reason: None,
        start_now: false,
        from_browser: false,
        category: None,
        mirrors: Vec::new(),
    }
}

/// Items in `save` whose stored paths point into `outside`: absolute, via `..`, a `../` final name.
fn tampered(save: &Path, outside: &Path) -> [DownloadRecord; 3] {
    let victim_part = outside.join("victim.sbpart");
    let dotted = save
        .join("..")
        .join(outside.file_name().unwrap())
        .join("victim.sbpart");
    [
        ("a1", &victim_part, ("x", DownloadState::Paused)),
        ("a2", &dotted, ("x", DownloadState::Paused)),
        ("a3", &victim_part, ("../victim", DownloadState::Completed)),
    ]
    .map(|(n, part, named)| {
        let id = format!("00000000-0000-4000-8000-0000000000{n}");
        record(&id, save, part, named)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_files_removes_only_own_files_inside_save_dir() {
    let kit = kit(1).await;
    kit.server.set_file(data(MIB));
    let save = TempDir::new("del-save");
    let outside = TempDir::new("del-outside");
    let victims = ["victim.sbpart", "victim"].map(|n| outside.path().join(n));
    for victim in &victims {
        std::fs::write(victim, b"x").unwrap();
    }
    let engine = sb_engine::Engine::new(kit.platform(), kit.config())
        .await
        .unwrap();
    let records = tampered(save.path(), outside.path());
    for rec in &records {
        engine.store().save_download(rec).await.unwrap();
    }
    engine.start();
    for rec in &records {
        remove_with_files(&engine, &rec.id).await;
    }
    let kept = victims.iter().all(|v| v.exists());
    assert!(kept, "a file outside saveDir was deleted");
    assert!(engine.downloads().await.is_empty());

    // The item's own completed file goes; a neighbour in the same folder stays.
    wait_until(Duration::from_secs(10), || engine.channels().len() == 1).await;
    std::fs::write(save.path().join("other.txt"), b"mine").unwrap();
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    remove_with_files(&engine, &item.id).await;
    assert!(!save.path().join(&done.name).exists());
    assert!(save.path().join("other.txt").exists());
    engine.shutdown();
}

async fn open_file(engine: &Engine, id: &str) -> Result<(), AppError> {
    let req = DownloadOpenReq {
        id: id.to_owned(),
        target: OpenTarget::File,
    };
    engine.download_open(req).await
}

/// M1: A completes, its file is moved away, B takes the same link. B gets its own name, and
/// removing A with deleteFiles touches neither B's file nor a stranger now under A's old name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_moved_completed_item_never_deletes_other_files() {
    let kit = kit(1).await;
    kit.server.set_file(data(MIB));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("own");
    let moved = TempDir::new("own-moved");
    let a = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let a_done = wait_state(&kit, &a.id, DownloadState::Completed, LONG).await;
    let a_path = save.path().join(&a_done.name);
    std::fs::rename(&a_path, moved.path().join(&a_done.name)).unwrap();

    let b = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    assert_ne!(
        b.name, a_done.name,
        "a list item's name was handed out again"
    );
    let b_done = wait_state(&kit, &b.id, DownloadState::Completed, LONG).await;
    std::fs::write(&a_path, b"someone else's file").unwrap();

    let open = open_file(&engine, &a.id).await;
    assert_eq!(open.unwrap_err().code, ErrorCode::FileMissing);
    assert!(kit.shell.opened().is_empty());
    remove_with_files(&engine, &a.id).await;
    assert_eq!(std::fs::read(&a_path).unwrap(), b"someone else's file");
    assert!(save.path().join(&b_done.name).exists());
    assert!(moved.path().join(&a_done.name).exists());

    // B still owns its file, so its own removal deletes it.
    remove_with_files(&engine, &b.id).await;
    assert!(!save.path().join(&b_done.name).exists());
    engine.shutdown();
}

/// M2: no HTTP connection reaches link-local (cloud metadata) or, outside the testkit exemption,
/// loopback, whether it is the first hop or a redirect.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirects_and_links_to_local_addresses_are_refused() {
    let kit = kit(1).await;
    kit.server.set_file(data(KIB));
    let server = Scripted::start(|req: &Req| match req.path.as_str() {
        "/meta" => Reply::redirect("http://169.254.169.254/latest/meta-data/"),
        "/mapped" => Reply::redirect("http://[::ffff:169.254.169.254]/"),
        _ => Reply::Send("HTTP/1.1 404 Not Found".into(), Vec::new()),
    })
    .await;
    let engine = engine(&kit, kit.config()).await;
    let probe = |url: String| {
        let engine = engine.clone();
        async move { engine.link_probe(probe_req(url)).await }
    };
    for path in ["/meta", "/mapped"] {
        let started = Instant::now();
        let err = probe(server.url(path).to_string()).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::ConnectFailed, "{path}");
        // Refused before dialing, not a connect timeout.
        assert!(started.elapsed() < Duration::from_secs(2), "{path}");
    }
    let file = kit.server.file_url().to_string();
    assert!(probe(file.clone()).await.is_ok());
    kit.net.set_allow_loopback(false);
    assert_eq!(
        probe(file).await.unwrap_err().code,
        ErrorCode::ConnectFailed
    );
    engine.shutdown();
}

fn status_param(err: &AppError) -> Option<&ParamValue> {
    err.params.as_ref().and_then(|p| p.get("status"))
}

/// `/loop/N` redirects forever, `/hops/N` takes N+1 redirects to the testkit file, plus bad targets.
fn redirect_script(file_url: String) -> impl Fn(&Req) -> Reply + Send + Sync + 'static {
    move |req| {
        let path = req.path.as_str();
        if let Some(n) = path.strip_prefix("/loop/") {
            let next: u32 = n.parse().unwrap_or(0) + 1;
            return Reply::redirect(&format!("/loop/{next}"));
        }
        if let Some(n) = path.strip_prefix("/hops/") {
            let left: u32 = n.parse().unwrap_or(0);
            return match left {
                0 => Reply::redirect(&file_url),
                _ => Reply::redirect(&format!("/hops/{}", left - 1)),
            };
        }
        match path {
            "/ftp" => Reply::redirect("ftp://127.0.0.1/x"),
            "/local" => Reply::redirect("file:///etc/passwd"),
            "/big" => Reply::Send(
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/{}",
                    (1u64 << 50) + 1
                ),
                vec![0],
            ),
            _ => Reply::Send("HTTP/1.1 404 Not Found".into(), Vec::new()),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirects_are_limited_and_every_hop_is_rechecked() {
    let kit = kit(1).await;
    kit.server.set_file(data(MIB));
    let server = Scripted::start(redirect_script(kit.server.file_url().to_string())).await;
    let engine = engine(&kit, kit.config()).await;
    let probe = |path: &str| {
        let url = server.url(path).to_string();
        let engine = engine.clone();
        async move { engine.link_probe(probe_req(url)).await }
    };
    // 10 redirects are fine (the last one to another origin); the 11th is not.
    let ok = probe("/hops/9").await.unwrap();
    assert_eq!(
        (ok.file_name.as_str(), ok.size_bytes, ok.range_supported),
        ("file.bin", Some(MIB as u64), true)
    );
    for (path, code) in [
        ("/hops/10", ErrorCode::TooManyRedirects),
        ("/loop/0", ErrorCode::TooManyRedirects),
        ("/ftp", ErrorCode::InvalidUrl),
        ("/local", ErrorCode::InvalidUrl),
    ] {
        assert_eq!(probe(path).await.unwrap_err().code, code, "{path}");
    }
    assert_eq!(
        probe("/big").await.unwrap_err(),
        AppError::invalid_input("sizeBytes")
    );
    let gone = probe("/missing?token=s3cret").await.unwrap_err();
    assert_eq!(
        (gone.code, status_param(&gone)),
        (ErrorCode::HttpStatus, Some(&ParamValue::Int(404)))
    );
    let shown = serde_json::to_string(&gone).unwrap();
    assert!(
        !shown.contains("s3cret") && !shown.contains("127.0.0.1"),
        "{shown}"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_server_ends_the_probe_after_15s() {
    let kit = kit(1).await;
    let server = Scripted::start(|_| Reply::Hang).await;
    let engine = engine(&kit, kit.config()).await;
    let started = Instant::now();
    let url = server.url("/hang").to_string();
    let err = engine.link_probe(probe_req(url)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::ProbeTimeout);
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(15) && took < Duration::from_secs(18),
        "{took:?}"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_ranges_downloads_on_one_channel() {
    let kit = kit(2).await;
    let source = data(4 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_mode(ServeMode::NoRanges);
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("noranges");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(
        done.single_channel_reason,
        Some(SingleChannelReason::NoRanges)
    );
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );
    assert!(
        rx(&kit, 1) < 64 * KIB as u64,
        "the second channel carried data"
    );
    engine.shutdown();
}

fn running(list: &[sb_core::api::DownloadSummary]) -> usize {
    let active = |s: &&sb_core::api::DownloadSummary| {
        matches!(s.state, DownloadState::Probing | DownloadState::Downloading)
    };
    list.iter().filter(active).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn at_most_max_active_items_download_and_the_rest_wait_queued() {
    let kit = kit(2).await;
    let source = data(8 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let mut config = kit.config();
    config.defaults.max_active_downloads = 1;
    let engine = engine(&kit, config).await;
    let save = TempDir::new("queue");
    for _ in 0..3 {
        add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    }
    wait_until_async(LONG, || async { running(&engine.downloads().await) == 1 }).await;
    let list = engine.downloads().await;
    let queued = list
        .iter()
        .filter(|s| s.state == DownloadState::Queued)
        .count();
    assert_eq!((running(&list), queued), (1, 2));
    kit.server.set_throttle(None);
    wait_until_async(LONG, || async {
        let list = engine.downloads().await;
        assert!(running(&list) <= 1, "more than one item running");
        list.iter().all(|s| s.state == DownloadState::Completed)
    })
    .await;
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn combining_off_moves_running_and_new_items_to_the_default_channel() {
    let kit = kit(2).await;
    let source = data(12 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(512 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("combining");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || {
        rx(&kit, 0) > 512 * KIB as u64 && rx(&kit, 1) > 512 * KIB as u64
    })
    .await;
    engine.set_combining(false);
    let second_before = rx(&kit, 1);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );
    assert!(
        rx(&kit, 1) - second_before < 2 * MIB as u64,
        "running item kept using channel 2"
    );

    kit.server.set_throttle(None);
    let second_before = rx(&kit, 1);
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert!(
        rx(&kit, 1) - second_before < 64 * KIB as u64,
        "new item used channel 2"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn too_many_requests_halves_the_channel_streams() {
    let kit = kit(1).await;
    let source = data(4 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("429");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_state(&kit, &item.id, DownloadState::Downloading, LONG).await;
    let target = || {
        engine
            .http_stream_targets(&item.id)
            .first()
            .map(|(_, t)| *t)
    };
    wait_until(LONG, || target().is_some()).await;
    let before = target().unwrap();
    kit.server.set_mode(ServeMode::TooManyRequests);
    wait_until(LONG, || target().is_some_and(|t| t <= before / 2)).await;
    kit.server.set_mode(ServeMode::Normal);
    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_http_error_keeps_part_file_and_ranges_and_retry_finishes() {
    let kit = kit(1).await;
    let source = data(8 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("retry");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until_async(LONG, || async {
        listed(&engine, &item.id).await.done_bytes > 0
    })
    .await;
    kit.server.set_mode(ServeMode::TooManyRequests);
    let failed = wait_state(&kit, &item.id, DownloadState::Error, LONG).await;
    let err = failed.error.clone().unwrap();
    assert_eq!(
        (err.code, status_param(&err)),
        (ErrorCode::HttpStatus, Some(&ParamValue::Int(429)))
    );
    assert!(failed.done_bytes > 0);
    assert!(save.path().join(format!("{}.sbpart", failed.name)).exists());
    kit.server.set_mode(ServeMode::Normal);
    kit.server.set_throttle(None);
    engine
        .download_retry(DownloadIdReq {
            id: item.id.clone(),
        })
        .await
        .unwrap();
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_eq!(done.notice, None::<DownloadNotice>);
    assert_eq!(
        sha(&std::fs::read(save.path().join(&done.name)).unwrap()),
        sha(&source)
    );
    engine.shutdown();
}
