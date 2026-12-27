//! HTTP test helpers: engine on testkit channels, probe + add, state waits, hashing, and a scripted
//! raw server for redirects, hangs and odd answers (modes the testkit Range server lacks).
#![allow(dead_code, reason = "each test file uses a different subset")]

use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{SHA256, digest};
use sb_core::api::{
    AddSource, ChannelHealth, DownloadAddReq, DownloadIdReq, DownloadRemoveReq, DownloadState,
    DownloadSummary, LinkProbeReq,
};
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::Testkit;
use sb_engine::{Engine, EngineConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use url::Url;

pub const KIB: usize = 1024;
pub const MIB: usize = 1024 * 1024;
pub const LONG: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(20);

pub async fn kit(channels: u8) -> Testkit {
    Testkit::start(channels).await.unwrap()
}

/// Starts an engine and waits until every testkit channel is healthy.
pub async fn engine(kit: &Testkit, config: EngineConfig) -> Arc<Engine> {
    let engine = Engine::new(kit.platform(), config).await.unwrap();
    engine.start();
    let n = kit.channel_ids().len();
    let ok = || {
        engine
            .channels()
            .iter()
            .filter(|c| c.health == ChannelHealth::Ok)
            .count()
            == n
    };
    wait_until(Duration::from_secs(10), ok).await;
    engine
}

/// Deterministic bytes where any shift by one position changes the content.
pub fn data(size: usize) -> Vec<u8> {
    let mut x: u32 = 0x9e37_79b9;
    (0..size)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

pub fn sha(bytes: &[u8]) -> Vec<u8> {
    digest(&SHA256, bytes).as_ref().to_vec()
}

pub async fn wait_until(within: Duration, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !ok() {
        assert!(
            Instant::now() < deadline,
            "condition not met within {within:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// Like `wait_until` for an async condition.
pub async fn wait_until_async<F: Future<Output = bool>>(
    within: Duration,
    mut ok: impl FnMut() -> F,
) {
    let deadline = Instant::now() + within;
    while !ok().await {
        assert!(
            Instant::now() < deadline,
            "condition not met within {within:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// A plain probe request (no browser handoff).
pub fn probe_req(url: String) -> LinkProbeReq {
    LinkProbeReq {
        url,
        handoff_id: None,
    }
}

/// Probes `url` and adds it over every testkit channel into `save_dir`.
pub async fn add(
    engine: &Arc<Engine>,
    kit: &Testkit,
    url: &Url,
    save_dir: &Path,
) -> DownloadSummary {
    let probe = engine.link_probe(probe_req(url.to_string())).await.unwrap();
    let req = DownloadAddReq {
        source: AddSource::Http {
            token: probe.token,
            mirrors: None,
        },
        save_dir: save_dir.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    engine.download_add(req).await.unwrap()
}

pub async fn pause(engine: &Arc<Engine>, id: &str) -> DownloadSummary {
    let req = DownloadIdReq { id: id.to_owned() };
    engine.download_pause(req).await.unwrap()
}

pub async fn resume(engine: &Arc<Engine>, id: &str) -> DownloadSummary {
    let req = DownloadIdReq { id: id.to_owned() };
    engine.download_resume(req).await.unwrap()
}

/// Removes the item with `deleteFiles: true`.
pub async fn remove_with_files(engine: &Arc<Engine>, id: &str) {
    let req = DownloadRemoveReq {
        id: id.to_owned(),
        delete_files: true,
    };
    engine.download_remove(req).await.unwrap();
}

/// The file at `path` has exactly the bytes of `source`.
pub fn assert_same_file(path: &Path, source: &[u8]) {
    assert_eq!(sha(&std::fs::read(path).unwrap()), sha(source));
}

/// The item's newest summary from the recorded `download:changed` events.
pub fn latest(kit: &Testkit, id: &str) -> Option<DownloadSummary> {
    kit.sink
        .events()
        .into_iter()
        .rev()
        .find_map(|(_, e)| match e {
            EngineEvent::DownloadChanged(s) if s.id == id => Some(s),
            _ => None,
        })
}

/// Waits for `state`; panics early with the item's error if it fails instead.
pub async fn wait_state(
    kit: &Testkit,
    id: &str,
    state: DownloadState,
    within: Duration,
) -> DownloadSummary {
    let deadline = Instant::now() + within;
    loop {
        let last = latest(kit, id);
        if let Some(s) = last.as_ref().filter(|s| s.state == state) {
            return s.clone();
        }
        let failed = last
            .as_ref()
            .is_some_and(|s| s.state == DownloadState::Error);
        assert!(
            !failed || state == DownloadState::Error,
            "item failed: {last:?}"
        );
        assert!(
            Instant::now() < deadline,
            "no {state:?} within {within:?}: {last:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// The item's summary as the engine lists it now (`doneBytes` = last saved ranges).
pub async fn listed(engine: &Arc<Engine>, id: &str) -> DownloadSummary {
    engine
        .downloads()
        .await
        .into_iter()
        .find(|s| s.id == id)
        .unwrap()
}

/// Bytes the server sent over testkit channel `index`.
pub fn rx(kit: &Testkit, index: usize) -> u64 {
    let ip = kit.net.source_ip(&kit.channel_ids()[index]).unwrap();
    kit.ledger.counters(ip).unwrap().rx_bytes
}

pub fn rx_total(kit: &Testkit) -> u64 {
    (0..kit.channel_ids().len()).map(|i| rx(kit, i)).sum()
}

/// One request as the scripted server sees it.
pub struct Req {
    pub path: String,
    pub range: Option<String>,
}

pub enum Reply {
    /// Head (status line + headers, without the blank line) and body; Content-Length is added.
    Send(String, Vec<u8>),
    /// Accepts and never answers.
    Hang,
}

impl Reply {
    pub fn redirect(location: &str) -> Self {
        Self::Send(
            format!("HTTP/1.1 302 Found\r\nLocation: {location}"),
            Vec::new(),
        )
    }
}

type Handler = Arc<dyn Fn(&Req) -> Reply + Send + Sync>;

/// A raw HTTP/1.1 server on 127.0.0.1 answering each request from a script; one request per connection.
pub struct Scripted {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Scripted {
    pub async fn start(handler: impl Fn(&Req) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler: Handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, handler.clone()));
            }
        });
        Self { addr, task }
    }

    pub fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.addr)).unwrap()
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(mut stream: TcpStream, handler: Handler) {
    let Some(req) = read_head(&mut stream).await else {
        return;
    };
    match handler(&req) {
        Reply::Hang => tokio::time::sleep(Duration::from_secs(3_600)).await,
        Reply::Send(head, body) => {
            let head = format!(
                "{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(&body).await;
        }
    }
}

async fn read_head(stream: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8(buf).ok()?;
    let mut lines = text.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let range = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_owned());
    Some(Req { path, range })
}
