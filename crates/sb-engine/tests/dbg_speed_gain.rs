//! DBG-1 repro (qa/debug-speed-gain.md): two channels, each with its own link capacity (one pacer
//! per source IP across all its connections; the testkit throttle is per connection and hides this).
//! A: independent caps; the scheduler should reach about their sum.
//! B: the second link answers health checks late while it carries data (latency under load).
#![cfg(feature = "testkit")]

mod http_support;

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::{ChannelHealth, DownloadState};
use sb_engine::Timing;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{TempDir, Testkit, fast_timing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use url::Url;

const FILE_BYTES: usize = 64 * MIB;
/// The user's links scaled by 1/2.5: Ethernet 10.5 MB/s, phone 7 MB/s.
const ETH_BPS: f64 = 4_200_000.0;
const PHONE_BPS: f64 = 2_800_000.0;
/// Small chunks keep each link's pacing smooth across its connections.
const CHUNK: usize = 16 * KIB;
const TRACE_PATH: &str = "/cdn-cgi/trace";
const FILE_PATH: &str = "/big.bin";
/// Longer than `HEALTH_TIMEOUT`: one late answer marks the link down.
const LATE_TRACE: Duration = Duration::from_millis(800);
/// Production health timing (15 s up / 4 s down / 4 s budget) scaled by 1/4, budget kept below `LATE_TRACE`.
const HEALTH_UP: Duration = Duration::from_millis(3_750);
const HEALTH_DOWN: Duration = Duration::from_millis(1_000);
const HEALTH_TIMEOUT: Duration = Duration::from_millis(300);
const HEAD_END: &[u8] = b"\r\n\r\n";
const MAX_HEAD: usize = 16 * 1024;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serialises every byte one source receives, across all its connections: one link's capacity.
struct Pacer {
    bps: f64,
    next: Mutex<Instant>,
}

impl Pacer {
    fn new(bps: f64) -> Self {
        Self {
            bps,
            next: Mutex::new(Instant::now()),
        }
    }

    async fn take(&self, bytes: usize) {
        let due = {
            let mut next = lock(&self.next);
            let start = (*next).max(Instant::now());
            *next = start + Duration::from_secs_f64(bytes as f64 / self.bps);
            *next
        };
        tokio::time::sleep_until(due.into()).await;
    }
}

struct Link {
    pacer: Pacer,
    public_ip: IpAddr,
    sent: AtomicU64,
    /// File bodies in flight on this link.
    busy: AtomicUsize,
    /// Health answer delay while the link carries file data (queueing delay under load).
    late_trace: Option<Duration>,
}

/// Counts a file body as in flight until dropped.
struct Busy<'a>(&'a AtomicUsize);

impl<'a> Busy<'a> {
    fn new(n: &'a AtomicUsize) -> Self {
        n.fetch_add(1, Ordering::Relaxed);
        Self(n)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct State {
    data: Vec<u8>,
    links: HashMap<IpAddr, Link>,
    /// First and last file byte of real transfers (the 1-byte link probe is not counted).
    window: Mutex<Option<(Instant, Instant)>>,
}

impl State {
    fn mark(&self) {
        let now = Instant::now();
        let mut w = lock(&self.window);
        *w = Some(w.map_or((now, now), |(first, _)| (first, now)));
    }
}

/// Keep-alive Range server on 127.0.0.1 that shapes each testkit channel by its source IP.
struct Shaped {
    addr: SocketAddr,
    state: Arc<State>,
    task: JoinHandle<()>,
}

impl Drop for Shaped {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Shaped {
    /// Channel 0 = "Ethernet" at `ETH_BPS`, channel 1 = "phone" at `PHONE_BPS`.
    async fn start(kit: &Testkit, phone_late_trace: Option<Duration>) -> Self {
        let ids = kit.channel_ids();
        let specs = [(ETH_BPS, None), (PHONE_BPS, phone_late_trace)];
        let links = ids
            .iter()
            .zip(specs)
            .enumerate()
            .map(|(i, (id, (bps, late_trace)))| {
                let link = Link {
                    pacer: Pacer::new(bps),
                    public_ip: IpAddr::V4(Ipv4Addr::new(198, 51, 100, i as u8 + 1)),
                    sent: AtomicU64::new(0),
                    busy: AtomicUsize::new(0),
                    late_trace,
                };
                (kit.net.source_ip(id).unwrap(), link)
            })
            .collect();
        let state = Arc::new(State {
            data: vec![0x5a; FILE_BYTES],
            links,
            window: Mutex::new(None),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(accept_loop(listener, state.clone()));
        Self { addr, state, task }
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.addr)).unwrap()
    }

    fn sent(&self, kit: &Testkit, index: usize) -> u64 {
        let src = kit.net.source_ip(&kit.channel_ids()[index]).unwrap();
        self.state.links[&src].sent.load(Ordering::Relaxed)
    }

    fn transfer_secs(&self) -> f64 {
        let (first, last) = lock(&self.state.window).unwrap();
        (last - first).as_secs_f64()
    }
}

async fn accept_loop(listener: TcpListener, state: Arc<State>) {
    while let Ok((stream, peer)) = listener.accept().await {
        tokio::spawn(serve_conn(state.clone(), stream, peer.ip()));
    }
}

async fn serve_conn(state: Arc<State>, mut stream: TcpStream, src: IpAddr) {
    let Some(link) = state.links.get(&src) else {
        return;
    };
    while let Some((path, range)) = read_head(&mut stream).await {
        let done = if path == TRACE_PATH {
            serve_trace(link, &mut stream).await
        } else {
            serve_file(&state, link, &mut stream, range.as_deref()).await
        };
        if done.is_err() {
            return;
        }
    }
}

/// Path and Range header of the next request (GET only, no body).
async fn read_head(stream: &mut TcpStream) -> Option<(String, Option<String>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(HEAD_END.len()).any(|w| w == HEAD_END) {
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_HEAD {
            return None;
        }
    }
    let text = String::from_utf8(buf).ok()?;
    let mut lines = text.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let range = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_owned());
    Some((path, range))
}

async fn serve_trace(link: &Link, stream: &mut TcpStream) -> io::Result<()> {
    let loaded = link.busy.load(Ordering::Relaxed) > 0;
    if let Some(delay) = link.late_trace.filter(|_| loaded) {
        tokio::time::sleep(delay).await;
    }
    let body = format!("h=dbg\nip={}\n", link.public_ip);
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await
}

/// `bytes=a-b` → `a..b+1` within `total`.
fn parse_range(header: &str, total: u64) -> Option<Range<u64>> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let start: u64 = a.trim().parse().ok()?;
    let end = b.trim().parse::<u64>().ok()?.saturating_add(1).min(total);
    (start < end).then_some(start..end)
}

fn file_head(span: &Range<u64>, total: u64, ranged: bool) -> String {
    let status = if ranged {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"dbg1\"\r\n\
         Last-Modified: Mon, 01 Jan 2024 00:00:00 GMT\r\n",
        span.end - span.start
    );
    if ranged {
        let last = span.end - 1;
        head.push_str(&format!(
            "Content-Range: bytes {}-{last}/{total}\r\n",
            span.start
        ));
    }
    head.push_str("\r\n");
    head
}

async fn serve_file(
    state: &State,
    link: &Link,
    stream: &mut TcpStream,
    range: Option<&str>,
) -> io::Result<()> {
    let total = state.data.len() as u64;
    let ranged = range.and_then(|r| parse_range(r, total));
    let span = ranged.clone().unwrap_or(0..total);
    stream
        .write_all(file_head(&span, total, ranged.is_some()).as_bytes())
        .await?;
    let probe = span.end - span.start <= 1;
    let _busy = Busy::new(&link.busy);
    let body = state
        .data
        .get(span.start as usize..span.end as usize)
        .unwrap_or_default();
    for chunk in body.chunks(CHUNK) {
        link.pacer.take(chunk.len()).await;
        stream.write_all(chunk).await?;
        link.sent.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        if !probe {
            state.mark();
        }
    }
    Ok(())
}

/// How often the channel went to `NoInternet` according to `channels:changed`.
fn drops_to_no_internet(kit: &Testkit, id: &str) -> usize {
    let mut last = None;
    let mut drops = 0;
    for (_, event) in kit.sink.events() {
        let EngineEvent::ChannelsChanged(list) = event else {
            continue;
        };
        let health = list.iter().find(|c| c.id == id).map(|c| c.health);
        if health == Some(ChannelHealth::NoInternet) && health != last {
            drops += 1;
        }
        last = health;
    }
    drops
}

struct Outcome {
    /// Average combined speed / best single link capacity (SC-001 wants ≥ 1.6).
    gain: f64,
    phone_share: f64,
    phone_drops: usize,
}

/// One download over both shaped channels: production stream logic, scaled health timing.
async fn run(phone_late_trace: Option<Duration>) -> Outcome {
    let kit = kit(2).await;
    let shaped = Shaped::start(&kit, phone_late_trace).await;
    let timing = Timing {
        health: HEALTH_UP,
        health_down: HEALTH_DOWN,
        health_timeout: HEALTH_TIMEOUT,
        ..fast_timing()
    };
    let mut config = kit.config().with_timing(timing);
    config.health_endpoints = vec![shaped.url(TRACE_PATH)];
    let engine = engine(&kit, config).await;
    let save = TempDir::new("dbg-gain");
    let item = add(&engine, &kit, &shaped.url(FILE_PATH), save.path()).await;
    wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    engine.shutdown();
    let (eth, phone) = (shaped.sent(&kit, 0) as f64, shaped.sent(&kit, 1) as f64);
    let secs = shaped.transfer_secs();
    let outcome = Outcome {
        gain: FILE_BYTES as f64 / secs / ETH_BPS,
        phone_share: phone / (eth + phone),
        phone_drops: drops_to_no_internet(&kit, &kit.channel_ids()[1]),
    };
    eprintln!(
        "DBG-1 late_trace={phone_late_trace:?} secs={secs:.2} gain={:.2} phone_share={:.2} \
         phone_drops={} (ideal gain {:.2}, ideal share {:.2})",
        outcome.gain,
        outcome.phone_share,
        outcome.phone_drops,
        (ETH_BPS + PHONE_BPS) / ETH_BPS,
        PHONE_BPS / (ETH_BPS + PHONE_BPS),
    );
    outcome
}

/// Clears the HTTP scheduler: with two independent link caps the download reaches about their sum.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn independent_link_caps_add_up() {
    let out = run(None).await;
    assert_eq!(out.phone_drops, 0);
    assert!(out.gain >= 1.45, "gain {:.2}", out.gain);
    assert!(
        out.phone_share >= 0.33,
        "phone share {:.2}",
        out.phone_share
    );
}

/// Current behaviour (the fix should flip this test): one late health answer while the link is
/// loaded marks it `NoInternet`, `balance()` aborts its lane and the phone's share collapses.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn late_health_answer_under_load_drops_the_phone_lane() {
    let out = run(Some(LATE_TRACE)).await;
    assert!(
        out.phone_drops >= 1,
        "phone never flapped (gain {:.2})",
        out.gain
    );
}
