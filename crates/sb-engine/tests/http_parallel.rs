//! T086: a channel's real parallel connections, as the server sees them, follow the target while
//! streams run, and connections dropped together do not end the download.
#![cfg(feature = "testkit")]

mod http_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::{DownloadState, SettingsUpdateReq};
use sb_core::settings::DEFAULT_CONNECTIONS_PER_CHANNEL;
use sb_engine::testkit::{ServeMode, TempDir, Testkit};
use sb_engine::{Engine, EngineConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const MAX: usize = DEFAULT_CONNECTIONS_PER_CHANNEL as usize;
/// The link probe and the probe at the start of the run each open their own connection.
const PROBES: usize = 2;
const PROBE_RANGE: (usize, usize) = (0, 0);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_connections_grow_back_after_a_throttle_while_streams_run() {
    let kit = kit(1).await;
    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(512 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("grow");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || kit.server.transfers() == MAX).await;

    // Every first stream has to end, or leftovers above the reduced target would look like growth.
    // Ranges finishing right after a halving may raise the target again; the next refusal halves it.
    let target = || usize::from(engine.http_stream_targets(&item.id)[0].1);
    kit.server.set_mode(ServeMode::TooManyRequests);
    wait_until(LONG, || kit.server.transfers() == 0).await;
    // Zero may be the gap between two ranges: let those streams meet the refusal too.
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_until(LONG, || kit.server.transfers() == 0 && target() <= MAX / 2).await;
    kit.server.set_mode(ServeMode::Normal);
    wait_until(LONG, || kit.server.transfers() == MAX).await;

    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connections_dropped_at_once_on_the_only_channel_do_not_fail_the_download() {
    let kit = kit(1).await;
    let source = data(8 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(256 * KIB as u64));
    let engine = engine(&kit, kit.config()).await;
    let save = TempDir::new("drops");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || kit.server.transfers() == MAX).await;
    kit.server.drop_transfers();
    wait_until(LONG, || kit.server.transfers() == 0).await;
    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}

async fn set_connections(engine: &Arc<Engine>, count: u8) {
    let req = SettingsUpdateReq {
        connections_per_channel: Some(count),
        ..Default::default()
    };
    engine.update_settings(req).await.unwrap();
}

/// Most connections the server saw at once within `window`; one reading may hit a gap between ranges.
async fn peak_transfers(kit: &Testkit, window: Duration) -> usize {
    let end = Instant::now() + window;
    let mut peak = 0;
    while Instant::now() < end {
        peak = peak.max(kit.server.transfers());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    peak
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_connections_setting_reaches_a_running_download() {
    const LOWERED: u8 = 3;
    const RAISED: u8 = 12;
    let kit = kit(1).await;
    let source = data(32 * MIB);
    kit.server.set_file(source.clone());
    kit.server.set_throttle(Some(512 * KIB as u64));
    let mut config = kit.config();
    // A settings update is refused without a valid folder.
    config.defaults.download_dir = "C:\\Users\\test\\Downloads".to_owned();
    let engine = engine(&kit, config).await;
    let save = TempDir::new("setting");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    wait_until(LONG, || kit.server.transfers() == MAX).await;

    set_connections(&engine, LOWERED).await;
    // One tick plus the ranges already running (512 KiB each, about 1 s).
    tokio::time::sleep(Duration::from_secs(2)).await;
    let peak = peak_transfers(&kit, Duration::from_secs(2)).await;
    assert_eq!(peak, usize::from(LOWERED));

    set_connections(&engine, RAISED).await;
    wait_until(LONG, || kit.server.transfers() == usize::from(RAISED)).await;

    kit.server.set_throttle(None);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
}

fn one_stream(kit: &Testkit) -> EngineConfig {
    let mut config = kit.config();
    config.defaults.connections_per_channel = 1;
    config
}

/// Files up to 16 MiB are fetched in ranges of exactly one 256 KiB write batch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consecutive_ranges_on_one_stream_share_one_connection() {
    let kit = kit(1).await;
    let source = data(4 * MIB);
    kit.server.set_file(source.clone());
    let engine = engine(&kit, one_stream(&kit)).await;
    let save = TempDir::new("reuse");
    let item = add(&engine, &kit, &kit.server.file_url(), save.path()).await;
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    assert_eq!(kit.server.file_connections(), PROBES + 1);
    engine.shutdown();
}

/// Keep-alive server with chunked 206 bodies; `finish` says whether the last chunk is ever sent.
struct ChunkedServer {
    url: Url,
    /// Connections that carried a range of the download, not a probe.
    range_connections: Arc<AtomicUsize>,
}

impl ChunkedServer {
    async fn start(source: Vec<u8>, finish: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file.bin", listener.local_addr().unwrap());
        let range_connections = Arc::new(AtomicUsize::new(0));
        let count = range_connections.clone();
        let source = Arc::new(source);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve_chunked(stream, source.clone(), finish, count.clone()));
            }
        });
        Self {
            url: Url::parse(&url).unwrap(),
            range_connections,
        }
    }
}

/// First and last byte of the next request's Range header; `None` once the client is gone.
async fn read_range(stream: &mut TcpStream) -> Option<(usize, usize)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    let head = String::from_utf8(head).ok()?.to_ascii_lowercase();
    let (_, range) = head.split_once("range: bytes=")?;
    let (first, last) = range.lines().next()?.split_once('-')?;
    Some((first.parse().ok()?, last.parse().ok()?))
}

async fn serve_chunked(
    mut stream: TcpStream,
    source: Arc<Vec<u8>>,
    finish: bool,
    count: Arc<AtomicUsize>,
) {
    let mut counted = false;
    while let Some((start, last)) = read_range(&mut stream).await {
        if (start, last) != PROBE_RANGE && !counted {
            counted = true;
            count.fetch_add(1, Ordering::Relaxed);
        }
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{last}/{}\r\n\
             Transfer-Encoding: chunked\r\n\r\n{:x}\r\n",
            source.len(),
            last - start + 1
        );
        let end: &[u8] = if finish { b"\r\n0\r\n\r\n" } else { b"\r\n" };
        for part in [head.as_bytes(), &source[start..=last], end] {
            if stream.write_all(part).await.is_err() {
                return;
            }
        }
    }
}

/// Downloads 8 one-batch ranges over one stream; returns the connections they took.
async fn chunked_range_connections(finish: bool) -> usize {
    let kit = kit(1).await;
    let source = data(2 * MIB);
    let server = ChunkedServer::start(source.clone(), finish).await;
    let engine = engine(&kit, one_stream(&kit)).await;
    let save = TempDir::new("chunked");
    let item = add(&engine, &kit, &server.url, save.path()).await;
    // Under the 30 s body timeout: an unfinished body may cost only a short wait per range.
    let within = Duration::from_secs(20);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, within).await;
    assert_same_file(&save.path().join(&done.name), &source);
    engine.shutdown();
    server.range_connections.load(Ordering::Relaxed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chunked_body_is_read_to_its_end_before_the_connection_is_reused() {
    assert_eq!(chunked_range_connections(true).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_body_that_never_ends_does_not_hang_and_its_connection_is_not_reused() {
    assert_eq!(chunked_range_connections(false).await, 8);
}
