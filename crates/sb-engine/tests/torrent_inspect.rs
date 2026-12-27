//! T009 torrent acceptance: path components checked before anything is added, trackers filtered
//! (D10), inspect cancel, duplicate info-hash, add/remove through librqbit with DHT off.
#![cfg(feature = "testkit")]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sb_core::api::{
    AddSource, AppError, DownloadAddReq, DownloadIdReq, DownloadKind, DownloadOpenReq,
    DownloadRemoveReq, DownloadState, ErrorCode, OpenTarget, TorrentInspectCancelReq,
    TorrentInspectReq, TorrentSource,
};
use sb_engine::Engine;
use sb_engine::store::{DownloadRecord, STORE_VERSION, TorrentRecord, ValidatorsRecord};
use sb_engine::testkit::{TempDir, Testkit};
use sb_engine::torrent::{inspect_bytes, tracker_allowed};

const FIXTURE: &[u8] = include_bytes!("fixtures/traversal.torrent");
const PIECE: u64 = 16_384;
const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

fn bstr(out: &mut Vec<u8>, s: &[u8]) {
    out.extend(s.len().to_string().as_bytes());
    out.push(b':');
    out.extend(s);
}

fn bint(out: &mut Vec<u8>, key: &str, n: u64) {
    bstr(out, key.as_bytes());
    out.extend(format!("i{n}e").as_bytes());
}

/// Synthetic single-file `.torrent` (keys in bencode order, no trackers).
fn single_file(name: &str, len: u64) -> Vec<u8> {
    let pieces = vec![0x22; 20 * len.div_ceil(PIECE) as usize];
    let mut info = b"d".to_vec();
    bint(&mut info, "length", len);
    bstr(&mut info, b"name");
    bstr(&mut info, name.as_bytes());
    bint(&mut info, "piece length", PIECE);
    bstr(&mut info, b"pieces");
    bstr(&mut info, &pieces);
    info.push(b'e');
    let mut out = b"d".to_vec();
    bstr(&mut out, b"info");
    out.extend(info);
    out.push(b'e');
    out
}

/// Synthetic multi-file `.torrent`: `files` are path components + length; one tier per tracker.
fn multi_file(name: &str, files: &[(&[&str], u64)], trackers: &[&str]) -> Vec<u8> {
    let total: u64 = files.iter().map(|(_, len)| len).sum();
    let pieces = vec![0x11; 20 * total.div_ceil(PIECE) as usize];
    let mut info = b"d".to_vec();
    bstr(&mut info, b"files");
    info.push(b'l');
    for (path, len) in files {
        info.push(b'd');
        bint(&mut info, "length", *len);
        bstr(&mut info, b"path");
        info.push(b'l');
        for part in *path {
            bstr(&mut info, part.as_bytes());
        }
        info.extend(b"ee");
    }
    info.push(b'e');
    bstr(&mut info, b"name");
    bstr(&mut info, name.as_bytes());
    bint(&mut info, "piece length", PIECE);
    bstr(&mut info, b"pieces");
    bstr(&mut info, &pieces);
    info.push(b'e');
    let mut out = b"d".to_vec();
    if !trackers.is_empty() {
        bstr(&mut out, b"announce-list");
        out.push(b'l');
        for t in trackers {
            out.push(b'l');
            bstr(&mut out, t.as_bytes());
            out.push(b'e');
        }
        out.push(b'e');
    }
    bstr(&mut out, b"info");
    out.extend(info);
    out.push(b'e');
    out
}

fn benign() -> Vec<u8> {
    multi_file(
        "Synthetic Set",
        &[(&["docs", "readme.txt"], 1_000), (&["data.bin"], 40_000)],
        &[],
    )
}

fn code(result: Result<impl std::fmt::Debug, AppError>) -> ErrorCode {
    result.expect_err("expected an error").code
}

#[test]
fn malicious_paths_are_invalid_torrent() {
    assert_eq!(
        code(inspect_bytes(FIXTURE)),
        ErrorCode::InvalidTorrent,
        "../x fixture"
    );
    let cases: [&[&str]; 6] = [
        &["..", "x"],
        &["C:\\x"],
        &["C:", "x"],
        &["a", "..", "..", "x"],
        &["x:ads"],
        &["con"],
    ];
    for parts in cases {
        let bytes = multi_file("ok", &[(parts, 10), (&["fine.txt"], 10)], &[]);
        assert_eq!(
            code(inspect_bytes(&bytes)),
            ErrorCode::InvalidTorrent,
            "{parts:?}"
        );
    }
    let bad_folder = multi_file("con", &[(&["a.txt"], 10)], &[]);
    assert_eq!(code(inspect_bytes(&bad_folder)), ErrorCode::InvalidTorrent);
    assert_eq!(
        code(inspect_bytes(b"not bencode")),
        ErrorCode::InvalidTorrent
    );
}

#[test]
fn benign_torrent_lists_files_and_keeps_only_safe_trackers() {
    let trackers = [
        "http://127.0.0.1:6969/announce",
        "udp://tracker.example.test:1337/announce",
        "http://169.254.169.254/latest",
        "http://2130706433/announce",
        "http://127.1/announce",
        "http://[::1]/announce",
        "http://localhost:8080/announce",
        "https://tracker.example.test/announce",
    ];
    let bytes = multi_file(
        "Synthetic Set",
        &[(&["docs", "readme.txt"], 1_000)],
        &trackers,
    );
    let inspected = inspect_bytes(&bytes).unwrap();
    assert_eq!(inspected.name, "Synthetic Set");
    assert_eq!(inspected.files[0].path, "docs/readme.txt");
    assert!(inspected.multi_file);

    let original = librqbit::torrent_from_bytes(&bytes).unwrap();
    let rebuilt = librqbit::torrent_from_bytes(&inspected.torrent_bytes).unwrap();
    assert_eq!(rebuilt.info_hash, original.info_hash, "info-hash unchanged");
    assert_eq!(inspected.info_hash, original.info_hash.as_string());
    let kept: Vec<String> = rebuilt
        .iter_announce()
        .map(|t| String::from_utf8_lossy(t.as_ref()).into_owned())
        .collect();
    assert_eq!(
        kept,
        vec!["https://tracker.example.test/announce".to_owned()]
    );
    assert!(!tracker_allowed("ftp://tracker.example.test/"));
}

async fn engine(kit: &Testkit) -> Arc<Engine> {
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    engine.set_torrent_dht(false);
    engine.start();
    engine
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_torrent_adds_nothing() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    assert_eq!(
        code(engine.torrent_inspect_bytes(FIXTURE).await),
        ErrorCode::InvalidTorrent
    );
    let relative = TorrentInspectReq {
        inspect_id: "7f3c2a10-0000-4000-8000-000000000001".into(),
        source: TorrentSource::File {
            path: "../x.torrent".into(),
        },
    };
    assert_eq!(
        code(engine.torrent_inspect(relative).await),
        ErrorCode::InvalidTorrent
    );
    let bad_id = TorrentInspectReq {
        inspect_id: "../../x".into(),
        source: TorrentSource::Magnet {
            uri: "magnet:?x".into(),
        },
    };
    assert_eq!(
        code(engine.torrent_inspect(bad_id).await),
        ErrorCode::InvalidInput
    );
    assert!(engine.torrent_summaries().await.is_empty());
    assert!(engine.store().load_downloads().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inspect_cancel_returns_metadata_cancelled() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let inspect_id = "7f3c2a10-0000-4000-8000-000000000002".to_owned();
    // TEST-NET tracker: never answers, so the fetch stays pending until cancelled.
    let uri = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\
               &tr=http%3A%2F%2F192.0.2.1%3A6969%2Fannounce";
    let req = TorrentInspectReq {
        inspect_id: inspect_id.clone(),
        source: TorrentSource::Magnet { uri: uri.into() },
    };
    let fetch = tokio::spawn({
        let engine = engine.clone();
        async move { engine.torrent_inspect(req).await }
    });
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!fetch.is_finished(), "fetch should still be pending");
    engine
        .torrent_inspect_cancel(TorrentInspectCancelReq { inspect_id })
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(5), fetch)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(code(result), ErrorCode::MetadataCancelled);
}

/// The second inspect (bytes or magnet) of a listed info-hash and a reused token are refused.
async fn assert_duplicates_refused(engine: &Arc<Engine>, info_hash: &str, req: &DownloadAddReq) {
    assert_eq!(
        code(engine.torrent_inspect_bytes(&benign()).await),
        ErrorCode::AlreadyExists
    );
    let magnet = TorrentInspectReq {
        inspect_id: "7f3c2a10-0000-4000-8000-000000000003".into(),
        source: TorrentSource::Magnet {
            uri: format!("magnet:?xt=urn:btih:{info_hash}"),
        },
    };
    assert_eq!(
        code(engine.torrent_inspect(magnet).await),
        ErrorCode::AlreadyExists
    );
    assert_eq!(
        code(engine.download_add(req.clone()).await),
        ErrorCode::NotFound,
        "token is single use"
    );
}

/// Inspects the benign torrent and builds its `download_add` request (both files) into `save`.
async fn benign_add_req(engine: &Arc<Engine>, kit: &Testkit, save: &Path) -> DownloadAddReq {
    let req = add_req(engine, kit, save, &benign()).await;
    let AddSource::Torrent { file_indexes, .. } = &req.source else {
        unreachable!("torrent request");
    };
    assert_eq!(file_indexes, &vec![0, 1]);
    req
}

/// `download_add` request for every file of `bytes` into `save`.
async fn add_req(engine: &Arc<Engine>, kit: &Testkit, save: &Path, bytes: &[u8]) -> DownloadAddReq {
    let meta = engine.torrent_inspect_bytes(bytes).await.unwrap();
    DownloadAddReq {
        source: AddSource::Torrent {
            token: meta.token,
            file_indexes: meta.files.iter().map(|f| f.index).collect(),
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    }
}

fn remove_req(id: &str, delete_files: bool) -> DownloadRemoveReq {
    DownloadRemoveReq {
        id: id.to_owned(),
        delete_files,
    }
}

/// `download_add {kind: torrent}` reaches librqbit; the item is listed once by `downloads()`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_info_hash_twice_is_already_exists_and_remove_deletes_own_files() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let save = TempDir::new("torrent-save");
    let req = benign_add_req(&engine, &kit, save.path()).await;
    let added = engine.download_add(req.clone()).await.unwrap();
    assert_eq!(added.kind, DownloadKind::Torrent);
    assert_eq!(added.state, DownloadState::Downloading);
    let info_hash = added.torrent.as_ref().unwrap().info_hash.clone();
    assert_eq!(added.size_bytes, Some(41_000));
    let folder = save.path().join("Synthetic Set");
    assert!(folder.join("docs").join("readme.txt").exists());
    assert_eq!(engine.downloads().await, vec![added.clone()]);
    assert_duplicates_refused(&engine, &info_hash, &req).await;

    engine
        .download_remove(remove_req(&added.id, true))
        .await
        .unwrap();
    assert!(!folder.exists(), "own folder removed");
    assert!(save.path().exists(), "saveDir itself stays");
    assert!(engine.downloads().await.is_empty());
    assert!(engine.store().load_downloads().await.is_empty());
}

/// deleteFiles on a torrent removes only its own files: a neighbour in saveDir and a foreign file
/// inside the torrent folder stay (and so does that folder).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torrent_delete_files_stays_inside_its_own_files() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let save = TempDir::new("torrent-del");
    let req = benign_add_req(&engine, &kit, save.path()).await;
    let added = engine.download_add(req).await.unwrap();
    let folder = save.path().join("Synthetic Set");
    let neighbour = save.path().join("other.txt");
    let foreign = folder.join("mine.txt");
    std::fs::write(&neighbour, b"keep").unwrap();
    std::fs::write(&foreign, b"keep").unwrap();
    let paused = engine
        .download_pause(DownloadIdReq {
            id: added.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(paused.state, DownloadState::Paused);

    engine
        .download_remove(remove_req(&added.id, true))
        .await
        .unwrap();
    assert!(neighbour.exists() && foreign.exists(), "foreign files kept");
    assert!(
        !folder.join("docs").exists(),
        "own files and empty folders gone"
    );
    assert!(!folder.join("data.bin").exists());
    assert!(engine.downloads().await.is_empty());
}

/// A stored torrent item is listed once, as a torrent, next to HTTP items (never re-queued as HTTP).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stored_torrent_items_are_listed_once_with_torrent_info() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    engine.set_torrent_dht(false);
    let save = TempDir::new("torrent-list");
    let record = stored_torrent(save.path());
    engine.store().save_download(&record).await.unwrap();
    engine.start();
    let list = engine.downloads().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, DownloadKind::Torrent);
    assert_eq!(list[0].state, DownloadState::Paused);
    let info = list[0].torrent.as_ref().unwrap();
    assert_eq!(info.info_hash, record.torrent.unwrap().info_hash);
}

/// A torrent has no file identity: "open file" on a finished one opens its own folder (T020:
/// the stored `part_path`, not `saveDir`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_file_on_a_completed_torrent_opens_its_own_folder() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    engine.set_torrent_dht(false);
    let save = TempDir::new("torrent-open");
    let mut record = stored_torrent(save.path());
    record.state = DownloadState::Completed;
    let folder = save.path().join("Stored Set");
    std::fs::create_dir(&folder).unwrap();
    engine.store().save_download(&record).await.unwrap();
    engine.start();
    let open = |target| DownloadOpenReq {
        id: record.id.clone(),
        target,
    };
    engine.download_open(open(OpenTarget::File)).await.unwrap();
    engine
        .download_open(open(OpenTarget::Folder))
        .await
        .unwrap();
    assert_eq!(kit.shell.opened(), vec![folder.clone(), folder]);
}

/// T020: a finished torrent leaves librqbit (its file handles close) and is `completed`;
/// deleteFiles still finds its files through the kept `.torrent` copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finished_torrent_is_released_and_delete_files_still_works() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let save = TempDir::new("torrent-release");
    let req = benign_add_req(&engine, &kit, save.path()).await;
    let added = engine.download_add(req).await.unwrap();
    let hash = added.torrent.as_ref().unwrap().info_hash.clone();
    let folder = save.path().join("Synthetic Set");
    assert!(engine.torrent_in_session(&hash).await);

    engine.torrent_finish_now(&added.id).await.unwrap();
    assert!(!engine.torrent_in_session(&hash).await, "released");
    let listed = engine.downloads().await;
    assert_eq!(listed[0].state, DownloadState::Completed);
    assert!(listed[0].completed_at.is_some());
    assert!(folder.join("data.bin").exists(), "files stay on disk");

    engine
        .download_remove(remove_req(&added.id, true))
        .await
        .unwrap();
    assert!(!folder.exists(), "own files found via the copy and deleted");
    assert!(save.path().exists());
}

/// T020 layout: one common top folder → straight into saveDir; files at the root → their own
/// folder, numbered when the name is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn layout_adds_a_folder_only_for_root_files() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let save = TempDir::new("torrent-layout");
    let show = multi_file(
        "Show Pack",
        &[(&["Show", "e1.bin"], 100), (&["Show", "e2.bin"], 100)],
        &[],
    );
    let req = add_req(&engine, &kit, save.path(), &show).await;
    let added = engine.download_add(req).await.unwrap();
    assert!(save.path().join("Show").join("e1.bin").exists());
    assert!(!save.path().join("Show Pack").exists());
    engine
        .download_remove(remove_req(&added.id, true))
        .await
        .unwrap();
    assert!(!save.path().join("Show").exists(), "own top folder removed");
    assert!(save.path().exists(), "saveDir itself stays");

    std::fs::create_dir(save.path().join("Synthetic Set")).unwrap();
    let req = benign_add_req(&engine, &kit, save.path()).await;
    engine.download_add(req).await.unwrap();
    let numbered = save.path().join("Synthetic Set (1)");
    assert!(numbered.join("docs").join("readme.txt").exists());
    assert!(numbered.join("data.bin").exists());
}

/// T020 layout: a single-file torrent gets `<saveDir>/<name without extension>/`, numbered
/// when taken; deleteFiles removes that folder again (the delete guard accepts it).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn single_file_torrent_gets_its_own_folder() {
    let kit = Testkit::start(1).await.unwrap();
    let engine = engine(&kit).await;
    let save = TempDir::new("torrent-single");
    std::fs::create_dir(save.path().join("Movie")).unwrap();
    let req = add_req(&engine, &kit, save.path(), &single_file("Movie.mkv", 500)).await;
    let added = engine.download_add(req).await.unwrap();
    let folder = save.path().join("Movie (1)");
    assert!(folder.join("Movie.mkv").exists());
    assert!(
        !save.path().join("Movie.mkv").exists(),
        "never loose in saveDir"
    );
    engine
        .download_remove(remove_req(&added.id, true))
        .await
        .unwrap();
    assert!(!folder.exists(), "own folder removed");
    assert!(
        save.path().join("Movie").exists(),
        "the user's folder stays"
    );
}

fn stored_torrent(save: &Path) -> DownloadRecord {
    DownloadRecord {
        version: STORE_VERSION,
        id: "00000000-0000-4000-8000-000000000071".to_owned(),
        kind: DownloadKind::Torrent,
        url: format!("magnet:?xt=urn:btih:{HASH}"),
        final_url: None,
        file_name: "Stored Set".to_owned(),
        save_dir: save.to_string_lossy().into_owned(),
        part_path: save.join("Stored Set").to_string_lossy().into_owned(),
        size_bytes: Some(10),
        validators: ValidatorsRecord::default(),
        state: DownloadState::Paused,
        done_ranges: Vec::new(),
        channel_ids: Vec::new(),
        single_channel_reason: None,
        notice: None,
        error: None,
        torrent: Some(TorrentRecord {
            info_hash: HASH.to_owned(),
            file_indexes: vec![0],
            uploaded_bytes: 0,
            seed_wanted: false,
            seed_stamps: Vec::new(),
        }),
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
