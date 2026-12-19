//! T030 seeding flow (D15, D16): pre-check, `checking` → `seeding` with `seedWanted` saved, the
//! metered gate, the file watcher, launch resume, removal, and the SOCKS `seed` user rules.
#![cfg(feature = "testkit")]

mod http_support;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use http_support::{latest, wait_state, wait_until};
use librqbit::storage::StorageFactoryExt;
use sb_core::api::{
    AddSource, BulkAction, ChannelId, DownloadAddReq, DownloadBulkReq, DownloadIdReq,
    DownloadNotice, DownloadRemoveReq, DownloadState, ErrorCode, SeedPauseReason,
};
use sb_engine::Engine;
use sb_engine::net::Dialer;
use sb_engine::socks::{SEED_USERNAME, SocksConfig, SocksServer, TunnelPolicy, Tunnels, USERNAME};
use sb_engine::store::DownloadRecord;
use sb_engine::testkit::{TempDir, Testkit, fast_timing};
use sb_engine::torrent::{SeedPlans, SeedStorageFactory, seed_session_options};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

const PIECE: u64 = 16_384;
const A_LEN: usize = 40_000;
const B_LEN: usize = 30_000;
const FOLDER: &str = "Seed Set";
const SEED_WAIT: Duration = Duration::from_secs(30);
/// Watcher every 5 ticks of 1 s (AC: a change is seen within 10 s).
const WATCH_WAIT: Duration = Duration::from_secs(10);
const IO_WAIT: Duration = Duration::from_secs(3);
const REP_OK: u8 = 0x00;
const REP_GENERAL: u8 = 0x01;

fn bstr(out: &mut Vec<u8>, s: &[u8]) {
    out.extend(s.len().to_string().as_bytes());
    out.push(b':');
    out.extend(s);
}

fn bint(out: &mut Vec<u8>, key: &str, n: u64) {
    bstr(out, key.as_bytes());
    out.extend(format!("i{n}e").as_bytes());
}

fn content(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn files() -> [(&'static str, Vec<u8>); 2] {
    [("a.bin", content(A_LEN, 1)), ("b.bin", content(B_LEN, 7))]
}

/// Bencoded `files` list of the info dict.
fn file_list(info: &mut Vec<u8>) {
    bstr(info, b"files");
    info.push(b'l');
    for (name, data) in files() {
        info.push(b'd');
        bint(info, "length", data.len() as u64);
        bstr(info, b"path");
        info.push(b'l');
        bstr(info, name.as_bytes());
        info.extend(b"ee");
    }
    info.push(b'e');
}

/// Two-file `.torrent` with the real SHA-1 piece hashes, one HTTP and one UDP tracker.
fn seed_torrent() -> Vec<u8> {
    let data: Vec<u8> = files().into_iter().flat_map(|(_, d)| d).collect();
    let pieces: Vec<u8> = data
        .chunks(PIECE as usize)
        .flat_map(|p| digest(&SHA1_FOR_LEGACY_USE_ONLY, p).as_ref().to_vec())
        .collect();
    let mut info = b"d".to_vec();
    file_list(&mut info);
    bstr(&mut info, b"name");
    bstr(&mut info, FOLDER.as_bytes());
    bint(&mut info, "piece length", PIECE);
    bstr(&mut info, b"pieces");
    bstr(&mut info, &pieces);
    info.push(b'e');
    let mut out = b"d".to_vec();
    bstr(&mut out, b"announce-list");
    out.push(b'l');
    for t in ["http://127.0.0.1:9/announce", "udp://127.0.0.1:9/announce"] {
        out.push(b'l');
        bstr(&mut out, t.as_bytes());
        out.push(b'e');
    }
    out.push(b'e');
    bstr(&mut out, b"info");
    out.extend(info);
    out.push(b'e');
    out
}

async fn kit() -> Testkit {
    Testkit::start(1).await.unwrap()
}

async fn engine(kit: &Testkit) -> Arc<Engine> {
    let config = kit.config().with_timing(fast_timing());
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    engine.set_torrent_dht(false);
    engine.start();
    engine
}

/// A completed (released) torrent item whose files now hold the real content.
struct Done {
    id: String,
    hash: String,
    folder: PathBuf,
}

async fn completed(engine: &Arc<Engine>, kit: &Testkit, save: &Path) -> Done {
    let meta = engine.torrent_inspect_bytes(&seed_torrent()).await.unwrap();
    let req = DownloadAddReq {
        source: AddSource::Torrent {
            token: meta.token,
            file_indexes: meta.files.iter().map(|f| f.index).collect(),
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    let added = engine.download_add(req).await.unwrap();
    let hash = added.torrent.as_ref().unwrap().info_hash.clone();
    engine.torrent_finish_now(&added.id).await.unwrap();
    let folder = save.join(FOLDER);
    for (name, data) in files() {
        std::fs::write(folder.join(name), data).unwrap();
    }
    Done {
        id: added.id,
        hash,
        folder,
    }
}

fn id_req(id: &str) -> DownloadIdReq {
    DownloadIdReq { id: id.to_owned() }
}

async fn stored(engine: &Engine, id: &str) -> DownloadRecord {
    let records = engine.store().load_downloads().await;
    records.into_iter().find(|r| r.id == id).unwrap()
}

async fn seeding(engine: &Arc<Engine>, kit: &Testkit, done: &Done) {
    let started = engine.torrent_seed_start(&id_req(&done.id)).await.unwrap();
    assert_eq!(started.state, DownloadState::Checking);
    wait_state(kit, &done.id, DownloadState::Seeding, SEED_WAIT).await;
}

async fn wait_seed_pause(kit: &Testkit, id: &str, want: Option<SeedPauseReason>) {
    let pause = || {
        latest(kit, id)
            .and_then(|s| s.torrent)
            .map(|t| t.seed_pause)
    };
    let ok = || pause() == Some(want);
    wait_until(SEED_WAIT, ok).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn checked_files_seed_pause_on_metered_and_stop_on_change() {
    let kit = kit().await;
    let engine = engine(&kit).await;
    let save = TempDir::new("seed-flow");
    let done = completed(&engine, &kit, save.path()).await;
    seeding(&engine, &kit, &done).await;
    let record = stored(&engine, &done.id).await;
    let torrent = record.torrent.unwrap();
    assert!(torrent.seed_wanted, "seedWanted persisted");
    assert_eq!(torrent.seed_stamps.len(), 2);
    assert!(engine.torrent_in_seed_session(&done.hash).await);
    assert!(
        !engine.torrent_in_session(&done.hash).await,
        "never back in the download session"
    );

    let channel = kit.channel_ids()[0].clone();
    kit.net.set_metered(&channel, true);
    wait_seed_pause(&kit, &done.id, Some(SeedPauseReason::NoChannel)).await;
    kit.net.set_metered(&channel, false);
    wait_seed_pause(&kit, &done.id, None).await;

    std::fs::rename(done.folder.join("b.bin"), done.folder.join("b.moved")).unwrap();
    let left = wait_state(&kit, &done.id, DownloadState::Completed, WATCH_WAIT).await;
    assert_eq!(
        left.notice,
        Some(DownloadNotice::FilesChangedSeedingStopped)
    );
    assert!(!stored(&engine, &done.id).await.torrent.unwrap().seed_wanted);
    assert!(!engine.torrent_in_seed_session(&done.hash).await);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_or_resized_files_refuse_the_start_and_add_nothing() {
    let kit = kit().await;
    let engine = engine(&kit).await;
    let save = TempDir::new("seed-precheck");
    let done = completed(&engine, &kit, save.path()).await;
    let b = done.folder.join("b.bin");
    std::fs::write(&b, content(B_LEN - 1, 7)).unwrap();
    let err = engine
        .torrent_seed_start(&id_req(&done.id))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::FilesChanged);
    std::fs::remove_file(&b).unwrap();
    let err = engine
        .torrent_seed_start(&id_req(&done.id))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::FilesChanged);
    assert!(
        !engine.torrent_in_seed_session(&done.hash).await,
        "nothing added"
    );
    assert_eq!(
        stored(&engine, &done.id).await.state,
        DownloadState::Completed
    );
    engine.shutdown();
}

/// A record that was `seeding` before `seedWanted` existed.
async fn store_legacy_seeding(engine: &Engine, save: &Path) -> String {
    let id = "00000000-0000-4000-8000-0000000000c1".to_owned();
    let rec: DownloadRecord = serde_json::from_value(serde_json::json!({
        "version": 1, "id": id, "kind": "torrent",
        "url": "magnet:?xt=urn:btih:00112233445566778899aabbccddeeff00112233",
        "fileName": "Legacy", "saveDir": save.to_string_lossy(),
        "partPath": save.join("Legacy").to_string_lossy(), "state": "seeding",
        "doneRanges": [], "channelIds": [], "addedAt": 1,
        "torrent": {"infoHash": "00112233445566778899aabbccddeeff00112233",
                    "fileIndexes": [0], "uploadedBytes": 0},
    }))
    .unwrap();
    engine.store().save_download(&rec).await.unwrap();
    id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn launch_resumes_seed_wanted_items_and_completes_legacy_seeding() {
    let kit = kit().await;
    let engine = engine(&kit).await;
    let save = TempDir::new("seed-launch");
    let done = completed(&engine, &kit, save.path()).await;
    seeding(&engine, &kit, &done).await;
    engine.shutdown();

    let config = kit.config().with_timing(fast_timing());
    let again = Engine::new(kit.platform(), config).await.unwrap();
    again.set_torrent_dht(false);
    let legacy = store_legacy_seeding(&again, save.path()).await;
    again.start();
    wait_state(&kit, &legacy, DownloadState::Completed, SEED_WAIT).await;
    let legacy_at = stored(&again, &legacy).await.completed_at;
    assert!(legacy_at.is_some(), "bulk remove's completed_at backstop");
    let ok = || latest(&kit, &done.id).is_some_and(|s| s.state == DownloadState::Checking);
    wait_until(SEED_WAIT, ok).await;
    wait_state(&kit, &done.id, DownloadState::Seeding, SEED_WAIT).await;
    assert!(again.torrent_in_seed_session(&done.hash).await);
    again.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_seeding_item_stops_seeding_and_keeps_its_files() {
    let kit = kit().await;
    let engine = engine(&kit).await;
    let save = TempDir::new("seed-remove");
    let done = completed(&engine, &kit, save.path()).await;
    seeding(&engine, &kit, &done).await;
    let req = DownloadRemoveReq {
        id: done.id.clone(),
        delete_files: false,
    };
    engine.download_remove(req).await.unwrap();
    assert!(!engine.torrent_in_seed_session(&done.hash).await);
    assert!(engine.store().load_downloads().await.is_empty());
    assert!(done.folder.join("a.bin").exists() && done.folder.join("b.bin").exists());
    engine.shutdown();
}

/// Orchestrator race fix: the delete decision is taken on the record removed under the lock,
/// so a completed torrent never loses its files to a bulk remove.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bulk_remove_of_a_completed_torrent_keeps_its_files() {
    let kit = kit().await;
    let engine = engine(&kit).await;
    let save = TempDir::new("seed-bulk");
    let done = completed(&engine, &kit, save.path()).await;
    let req = DownloadBulkReq {
        ids: vec![done.id.clone()],
        action: BulkAction::Remove,
    };
    let result = engine.download_bulk(req).await.unwrap();
    assert_eq!(result.done, 1, "{:?}", result.failed);
    assert!(engine.store().load_downloads().await.is_empty());
    assert!(done.folder.join("a.bin").exists() && done.folder.join("b.bin").exists());
    engine.shutdown();
}

#[test]
fn seeding_session_options_are_seed_only_through_the_seed_user() {
    let factory = SeedStorageFactory::new(Arc::new(SeedPlans::default()), fake_net());
    let url = "socks5://seed:pw@127.0.0.1:1080".to_owned();
    let opts = seed_session_options(url.clone(), factory.boxed());
    assert!(opts.dht.is_none() && opts.persistence.is_none() && opts.listen.is_none());
    assert!(!opts.fastresume && opts.disable_local_service_discovery);
    assert!(opts.default_storage_factory.is_some());
    assert_eq!(opts.connect.unwrap().proxy_url, Some(url));
}

fn fake_net() -> Arc<sb_engine::testkit::FakeNet> {
    let ledger = Arc::new(sb_engine::testkit::Ledger::default());
    Arc::new(sb_engine::testkit::FakeNet::new(ledger))
}

/// `pick` always finds a channel; the seed purpose only while `seed_ok` (non-metered left).
struct SeedPolicy {
    channel: ChannelId,
    seed_ok: AtomicBool,
}

impl TunnelPolicy for SeedPolicy {
    fn pick(&self, _open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        Some(self.channel.clone())
    }

    fn pick_seed(&self, _open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        self.seed_ok
            .load(Ordering::SeqCst)
            .then(|| self.channel.clone())
    }

    fn keeps_seed(&self, _channel: &ChannelId) -> bool {
        self.seed_ok.load(Ordering::SeqCst)
    }

    fn is_own_address(&self, _ip: IpAddr) -> bool {
        false
    }
}

async fn socks_rig(kit: &Testkit) -> (SocksServer, Arc<SeedPolicy>) {
    let policy = Arc::new(SeedPolicy {
        channel: kit.channel_ids()[0].clone(),
        seed_ok: AtomicBool::new(false),
    });
    let config = SocksConfig {
        dialer: Dialer::new(kit.net.clone()),
        policy: policy.clone(),
        tunnels: Arc::new(Tunnels::default()),
    };
    (SocksServer::start(config).await.unwrap(), policy)
}

async fn read_n(stream: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    let read = tokio::time::timeout(IO_WAIT, stream.read_exact(&mut buf)).await;
    read.expect("read timed out").expect("read failed");
    buf
}

/// Greeting + user/pass auth as `user`; returns the stream and the auth status.
async fn authed(server: &SocksServer, user: &str) -> (TcpStream, Vec<u8>) {
    let mut stream = TcpStream::connect(server.addr()).await.unwrap();
    stream.write_all(&[5, 1, 2]).await.unwrap();
    assert_eq!(read_n(&mut stream, 2).await, vec![5, 2]);
    let password = server.password();
    let mut auth = vec![1, user.len() as u8];
    auth.extend(user.as_bytes());
    auth.push(password.len() as u8);
    auth.extend(password.as_bytes());
    stream.write_all(&auth).await.unwrap();
    let status = read_n(&mut stream, 2).await;
    (stream, status)
}

/// CONNECT to `to` as `user`; returns the stream and the reply code.
async fn connect(server: &SocksServer, user: &str, to: SocketAddr) -> (TcpStream, u8) {
    let (mut stream, status) = authed(server, user).await;
    assert_eq!(status, vec![1, 0], "{user} authenticates");
    let IpAddr::V4(ip) = to.ip() else {
        panic!("IPv4 host address in the test container")
    };
    let mut req = vec![5, 1, 0, 1];
    req.extend(ip.octets());
    req.extend(to.port().to_be_bytes());
    stream.write_all(&req).await.unwrap();
    let reply = read_n(&mut stream, 10).await;
    (stream, reply[1])
}

/// Echo server on a non-loopback address of this host.
async fn echo_server() -> SocketAddr {
    let udp = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    udp.connect("192.0.2.1:9").await.unwrap();
    let listener = TcpListener::bind(SocketAddr::new(udp.local_addr().unwrap().ip(), 0));
    let listener = listener.await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut rx, mut tx) = stream.split();
                let _ = tokio::io::copy(&mut rx, &mut tx).await;
            });
        }
    });
    addr
}

async fn assert_echo(stream: &mut TcpStream) {
    stream.write_all(b"ping").await.unwrap();
    assert_eq!(read_n(stream, 4).await, b"ping");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn seed_user_never_falls_back_to_metered_and_its_tunnels_close_on_recheck() {
    let kit = kit().await;
    let echo = echo_server().await;
    let (server, policy) = socks_rig(&kit).await;
    assert!(
        server
            .seed_proxy_url()
            .starts_with(&format!("socks5://{SEED_USERNAME}:"))
    );
    assert!(
        server
            .seed_proxy_url()
            .ends_with(&format!("@{}", server.addr()))
    );

    let (_, reply) = connect(&server, SEED_USERNAME, echo).await;
    assert_eq!(
        reply, REP_GENERAL,
        "only metered left: refused, no fallback"
    );
    let (mut download, reply) = connect(&server, USERNAME, echo).await;
    assert_eq!(reply, REP_OK);

    policy.seed_ok.store(true, Ordering::SeqCst);
    let (mut seed, reply) = connect(&server, SEED_USERNAME, echo).await;
    assert_eq!(reply, REP_OK);
    assert_echo(&mut seed).await;
    policy.seed_ok.store(false, Ordering::SeqCst);
    server.recheck_seed();
    let mut byte = [0u8; 1];
    let n = tokio::time::timeout(IO_WAIT, seed.read(&mut byte)).await;
    assert_eq!(n.expect("seed tunnel still open").unwrap_or(0), 0);
    assert_echo(&mut download).await;

    let (_, status) = authed(&server, "other").await;
    assert_eq!(status, vec![1, 1], "unknown username refused");
}
