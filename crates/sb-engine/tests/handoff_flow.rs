//! T034 browser handoff, app side: re-validation, rate window and queue cap, single-use ids, TTL,
//! the in-memory cookie context on the wire (exact origin, per-run drop after leaving it), and no
//! context value in events, bootstrap parts, summaries or store files.
#![cfg(feature = "testkit")]

mod http_support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http_support::*;
use sb_core::api::{
    AddSource, AppError, DownloadAddReq, DownloadState, ErrorCode, HandoffIdReq, LinkProbeReq,
    SourceBrowser,
};
use sb_core::handoff::{AppRefuseReason, AppReply, HostMsg};
use sb_engine::Engine;
use sb_engine::handoff::HandoffNow;
use sb_engine::platform::EngineEvent;
use sb_engine::testkit::{TempDir, Testkit};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use url::Url;

const COOKIE: &str = "sid=handoff-cookie-value";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 UniqueTestAgent";
/// Host differs from every URL host; its path and query must never leave the engine.
const FOREIGN_REFERRER: &str = "http://referrer-site.test/secret/page?token=QQQ#frag";
const SHORT: Duration = Duration::from_secs(20);

fn id(n: u32) -> String {
    format!("3f2a1b0c-9d8e-4f7a-8b6c-{n:012x}")
}

fn handoff(id: &str, url: &str, cookies: Option<&str>, referrer: &str) -> HostMsg {
    let msg = json!({
        "type": "handoff", "id": id, "url": url, "fileName": "file.bin", "sizeBytes": null,
        "referrer": referrer, "userAgent": UA, "cookies": cookies, "via": "download",
    });
    serde_json::from_value(msg).unwrap()
}

fn accepted(reply: &AppReply) -> bool {
    matches!(reply, AppReply::Accepted { .. })
}

fn refused(reason: AppRefuseReason) -> impl Fn(&AppReply) -> bool {
    move |r| matches!(r, AppReply::Refused { id: Some(_), reason: got } if *got == reason)
}

// ---------- a header-recording HTTP server (one request per connection) ----------

#[derive(Debug, Clone)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
}

impl Seen {
    fn all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    fn one(&self, name: &str) -> Option<&str> {
        self.all(name).first().copied()
    }
}

enum Reply {
    Send(String, Vec<u8>),
    Hang,
}

fn redirect(to: &Url) -> Reply {
    Reply::Send(format!("HTTP/1.1 302 Found\r\nLocation: {to}"), Vec::new())
}

fn forbidden() -> Reply {
    Reply::Send("HTTP/1.1 403 Forbidden".into(), Vec::new())
}

/// 206 for `Range: bytes=a-b`, else 200 with the whole body.
fn ranged(data: &[u8], seen: &Seen) -> Reply {
    let range = seen.one("range").and_then(|r| r.strip_prefix("bytes="));
    let span = range.and_then(|r| r.split_once('-')).and_then(|(a, b)| {
        let a: usize = a.parse().ok()?;
        let b: usize = b.parse::<usize>().ok()?.min(data.len() - 1);
        Some((a, b))
    });
    match span {
        Some((a, b)) => Reply::Send(
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r\nETag: \"v1\"",
                data.len()
            ),
            data[a..=b].to_vec(),
        ),
        None => Reply::Send("HTTP/1.1 200 OK".into(), data.to_vec()),
    }
}

type Handler = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;

struct Capture {
    addr: SocketAddr,
    listener: Option<TcpListener>,
    seen: Arc<Mutex<Vec<Seen>>>,
    task: Option<JoinHandle<()>>,
}

impl Capture {
    async fn bind() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self {
            addr: listener.local_addr().unwrap(),
            listener: Some(listener),
            seen: Arc::default(),
            task: None,
        }
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.addr)).unwrap()
    }

    fn serve(&mut self, handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) {
        let listener = self.listener.take().unwrap();
        let handler: Handler = Arc::new(handler);
        let seen = self.seen.clone();
        self.task = Some(tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, handler.clone(), seen.clone()));
            }
        }));
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn seen_at(&self, path: &str) -> Vec<Seen> {
        self.seen().into_iter().filter(|s| s.path == path).collect()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn answer(mut stream: TcpStream, handler: Handler, seen: Arc<Mutex<Vec<Seen>>>) {
    let Some(req) = read_request(&mut stream).await else {
        return;
    };
    seen.lock().unwrap().push(req.clone());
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

async fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8(buf).ok()?;
    let mut lines = text.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Some(Seen { path, headers })
}

// ---------- engine helpers ----------

async fn probe_with(engine: &Arc<Engine>, url: &Url, handoff_id: &str) -> Result<String, AppError> {
    let req = LinkProbeReq {
        url: url.to_string(),
        handoff_id: Some(handoff_id.to_owned()),
    };
    Ok(engine.link_probe(req).await?.token)
}

async fn add_token(
    engine: &Arc<Engine>,
    kit: &Testkit,
    token: String,
    save: &Path,
) -> Result<sb_core::api::DownloadSummary, AppError> {
    let req = DownloadAddReq {
        source: AddSource::Http {
            token,
            mirrors: None,
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    engine.download_add(req).await
}

fn offers_emitted(kit: &Testkit) -> usize {
    kit.sink
        .events()
        .iter()
        .filter(|(_, e)| matches!(e, EngineEvent::Handoff(_)))
        .count()
}

async fn started(kit: &Testkit) -> Arc<Engine> {
    engine(kit, kit.config()).await
}

// ---------- tests ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_revalidates_every_message() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let url = "https://files.example/a.zip";
    let bad = [
        handoff("not-a-uuid", url, None, FOREIGN_REFERRER),
        handoff(&id(1), url, Some("a=1\r\nX-Injected: 1"), FOREIGN_REFERRER),
        handoff(&id(2), "file:///C:/Windows/win.ini", None, FOREIGN_REFERRER),
        handoff(&id(3), url, None, "https://user:pw@site.example/"),
    ];
    for msg in &bad {
        let reply = engine.handoff_message(msg);
        let invalid = AppReply::Refused {
            id: None,
            reason: AppRefuseReason::Invalid,
        };
        assert_eq!(reply, invalid);
    }
    assert!(engine.handoffs().is_empty());
    let ping: HostMsg = serde_json::from_value(json!({ "type": "ping" })).unwrap();
    assert_eq!(engine.handoff_message(&ping), AppReply::Pong {});
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_per_minute_then_rate_limited_and_twenty_pending_then_queue_full() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let base = HandoffNow::current();
    let at = |secs: u64| HandoffNow {
        instant: base.instant + Duration::from_secs(secs),
        ms: base.ms + i64::try_from(secs * 1000).unwrap(),
    };
    let send = |n: u32, secs: u64| {
        let msg = handoff(
            &id(n),
            &format!("https://f.example/{n}"),
            None,
            FOREIGN_REFERRER,
        );
        engine.handoff_message_at(&msg, at(secs))
    };
    for n in 0..10 {
        assert!(accepted(&send(n, 0)), "offer {n}");
    }
    assert!(refused(AppRefuseReason::RateLimited)(&send(10, 0)));
    for n in 10..20 {
        assert!(accepted(&send(n, 61)), "offer {n}");
    }
    assert_eq!(engine.handoffs().len(), 20);
    assert!(refused(AppRefuseReason::QueueFull)(&send(20, 122)));
    // A known id is answered before the queue and rate checks.
    assert!(accepted(&send(0, 122)));
    assert_eq!(engine.handoffs().len(), 20);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repeated_id_keeps_the_first_offer_and_ctx() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let mut server = Capture::bind().await;
    let data = data(64 * KIB);
    server.serve(move |seen| ranged(&data, seen));
    let (first_url, other_url) = (server.url("/first"), server.url("/other"));
    let hid = id(7);
    let first = handoff(&hid, first_url.as_str(), Some(COOKIE), FOREIGN_REFERRER);
    assert!(accepted(&engine.handoff_message(&first)));
    let repeat = handoff(
        &hid,
        other_url.as_str(),
        Some("sid=attacker"),
        FOREIGN_REFERRER,
    );
    assert!(accepted(&engine.handoff_message(&repeat)));
    let offers = engine.handoffs();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].url, first_url.as_str());
    assert_eq!(offers_emitted(&kit), 1);
    // An offer alone never makes a request (R23).
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(server.seen().is_empty());
    probe_with(&engine, &first_url, &hid).await.unwrap();
    assert_eq!(server.seen_at("/first")[0].one("cookie"), Some(COOKIE));
    // An edited link gets no cookies, even with the offer's id.
    probe_with(&engine, &other_url, &hid).await.unwrap();
    assert!(
        server
            .seen_at("/other")
            .iter()
            .all(|s| s.one("cookie").is_none())
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cookie_only_on_the_handed_origin_referer_and_agent_on_every_request() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let (mut a, mut b) = (Capture::bind().await, Capture::bind().await);
    let file = b.url("/file");
    a.serve(move |seen| match seen.one("cookie") {
        Some(COOKIE) => redirect(&file),
        _ => forbidden(),
    });
    let source = data(1024 * KIB);
    let body = source.clone();
    b.serve(move |seen| ranged(&body, seen));
    let (handed, referrer) = (a.url("/dl"), a.url("/page?x=1#frag"));
    let hid = id(8);
    let msg = handoff(&hid, handed.as_str(), Some(COOKIE), referrer.as_str());
    assert!(accepted(&engine.handoff_message(&msg)));
    let save = TempDir::new("handoff-origin");
    let token = probe_with(&engine, &handed, &hid).await.unwrap();
    let item = add_token(&engine, &kit, token, save.path()).await.unwrap();
    assert!(item.from_browser);
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    assert_origin_headers(&a, &b);
    assert!(
        !engine.has_handoff_ctx(&item.id),
        "ctx dropped on completion"
    );
    assert!(
        engine.handoffs().is_empty(),
        "the offer ended with download_add"
    );
    assert!(accepted(&engine.handoff_message(&msg)));
    assert_eq!(offers_emitted(&kit), 1, "an ended id makes no new offer");
    engine.shutdown();
}

/// A got the cookie and the full referrer on every run's first hop; B never got the cookie and only
/// A's origin as Referer; both got exactly one User-Agent, the browser's.
fn assert_origin_headers(a: &Capture, b: &Capture) {
    // link_probe and the job's own probe each start a run at the handed URL: both carry the cookie.
    let at_a = a.seen_at("/dl");
    assert!(at_a.len() >= 2);
    let full = a.url("/page?x=1");
    for seen in &at_a {
        assert_eq!(seen.one("cookie"), Some(COOKIE));
        assert_eq!(seen.one("referer"), Some(full.as_str()));
    }
    let at_b = b.seen();
    assert!(at_b.len() >= 3, "probe hops and segments reached B");
    let a_origin = format!("http://{}/", a.addr);
    for seen in &at_b {
        assert_eq!(seen.one("cookie"), None, "B got a cookie at {}", seen.path);
        assert_eq!(seen.one("referer"), Some(a_origin.as_str()));
    }
    for seen in at_a.iter().chain(&at_b) {
        assert_eq!(seen.all("user-agent"), vec![UA]);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_left_the_origin_never_sends_the_cookie_again() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let (mut a, mut b) = (Capture::bind().await, Capture::bind().await);
    let (hop, back) = (b.url("/hop"), a.url("/file"));
    let source = data(1024 * KIB);
    let body = source.clone();
    a.serve(move |seen| match seen.path.as_str() {
        "/dl" => redirect(&hop),
        _ => ranged(&body, seen),
    });
    b.serve(move |_| redirect(&back));
    let handed = a.url("/dl");
    let hid = id(9);
    let msg = handoff(&hid, handed.as_str(), Some(COOKIE), FOREIGN_REFERRER);
    assert!(accepted(&engine.handoff_message(&msg)));
    let save = TempDir::new("handoff-bounce");
    let token = probe_with(&engine, &handed, &hid).await.unwrap();
    let item = add_token(&engine, &kit, token, save.path()).await.unwrap();
    let done = wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.path().join(&done.name), &source);
    assert!(
        a.seen_at("/dl")
            .iter()
            .all(|s| s.one("cookie") == Some(COOKIE))
    );
    let back_on_a = a.seen_at("/file");
    assert!(
        back_on_a.len() >= 2,
        "probe hops and segments came back to A"
    );
    assert!(back_on_a.iter().all(|s| s.one("cookie").is_none()));
    assert!(b.seen().iter().all(|s| s.one("cookie").is_none()));
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ttl_expiry_drops_offer_ctx_and_tokens() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let mut server = Capture::bind().await;
    let data = data(64 * KIB);
    server.serve(move |seen| ranged(&data, seen));
    let url = server.url("/f");
    let hid = id(10);
    let msg = handoff(&hid, url.as_str(), Some(COOKIE), FOREIGN_REFERRER);
    assert!(accepted(&engine.handoff_message(&msg)));
    let token = probe_with(&engine, &url, &hid).await.unwrap();
    let mut later = HandoffNow::current();
    later.instant += Duration::from_secs(31 * 60);
    engine.handoff_sweep(later);
    let expired = kit.sink.wait_for(
        SHORT,
        |e| matches!(e, EngineEvent::HandoffExpired(HandoffIdReq { id }) if *id == hid),
    );
    assert!(expired.await.is_some());
    assert!(engine.handoffs().is_empty());
    let save = TempDir::new("handoff-ttl");
    let late = add_token(&engine, &kit, token, save.path()).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
    let probe = probe_with(&engine, &url, &hid).await;
    assert_eq!(probe.unwrap_err().code, ErrorCode::NotFound);
    assert!(accepted(&engine.handoff_message(&msg)));
    assert!(
        engine.handoffs().is_empty(),
        "a tombstoned id makes no new offer"
    );
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn discard_and_removal_drop_the_ctx() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let mut server = Capture::bind().await;
    let data = data(1024 * KIB);
    server.serve(move |seen| match seen.one("range") {
        Some("bytes=0-0") => ranged(&data, seen),
        _ => Reply::Hang,
    });
    let url = server.url("/f");
    let (kept, dropped) = (id(11), id(12));
    for hid in [&kept, &dropped] {
        let msg = handoff(hid, url.as_str(), Some(COOKIE), FOREIGN_REFERRER);
        assert!(accepted(&engine.handoff_message(&msg)));
    }
    let stale = probe_with(&engine, &url, &dropped).await.unwrap();
    engine
        .handoff_discard(HandoffIdReq {
            id: dropped.clone(),
        })
        .unwrap();
    let save = TempDir::new("handoff-remove");
    let gone = add_token(&engine, &kit, stale, save.path()).await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotFound);
    let token = probe_with(&engine, &url, &kept).await.unwrap();
    let item = add_token(&engine, &kit, token, save.path()).await.unwrap();
    wait_state(&kit, &item.id, DownloadState::Downloading, SHORT).await;
    let paused = pause(&engine, &item.id).await;
    assert_eq!(paused.state, DownloadState::Paused);
    assert!(engine.has_handoff_ctx(&item.id), "pause keeps the ctx");
    remove_with_files(&engine, &item.id).await;
    assert!(!engine.has_handoff_ctx(&item.id));
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_401_or_403_asks_for_a_new_handoff() {
    let kit = kit(1).await;
    let mut server = Capture::bind().await;
    let data = data(1024 * KIB);
    server.serve(move |seen| match (seen.one("cookie"), seen.one("range")) {
        (Some(COOKIE), Some("bytes=0-0")) => ranged(&data, seen),
        (Some(COOKIE), _) => Reply::Hang,
        _ => forbidden(),
    });
    let url = server.url("/f");
    let save = TempDir::new("handoff-auth");
    let first = started(&kit).await;
    let hid = id(13);
    let msg = handoff(&hid, url.as_str(), Some(COOKIE), FOREIGN_REFERRER);
    assert!(accepted(&first.handoff_message(&msg)));
    let token = probe_with(&first, &url, &hid).await.unwrap();
    let item = add_token(&first, &kit, token, save.path()).await.unwrap();
    wait_state(&kit, &item.id, DownloadState::Downloading, SHORT).await;
    pause(&first, &item.id).await;
    first.shutdown();
    let second = started(&kit).await;
    assert!(!second.has_handoff_ctx(&item.id));
    resume(&second, &item.id).await;
    let failed = wait_state(&kit, &item.id, DownloadState::Error, SHORT).await;
    assert!(failed.from_browser);
    assert_eq!(failed.error.unwrap().code, ErrorCode::BrowserAuthRequired);
    second.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn contact_is_persisted_and_connected_flips_are_emitted() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let now = HandoffNow::current();
    let ping: HostMsg = serde_json::from_value(json!({ "type": "ping" })).unwrap();
    assert_eq!(engine.handoff_message_at(&ping, now), AppReply::Pong {});
    let on = kit.sink.wait_for(SHORT, |e| {
        matches!(e, EngineEvent::BrowserChanged(b) if b.connected && b.last_contact_at == Some(now.ms))
    });
    assert!(on.await.is_some());
    let file = kit.data_dir.path().join("settings.json");
    wait_until(SHORT, || {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v["lastContactAt"] == json!(now.ms))
    })
    .await;
    let two_hours = HandoffNow {
        instant: Instant::now(),
        ms: now.ms + 2 * 60 * 60 * 1000,
    };
    engine.handoff_sweep(two_hours);
    let off = kit.sink.wait_for(
        SHORT,
        |e| matches!(e, EngineEvent::BrowserChanged(b) if !b.connected),
    );
    assert!(off.await.is_some());
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_ctx_value_reaches_events_bootstrap_summaries_or_the_store() {
    let kit = kit(1).await;
    let engine = started(&kit).await;
    let mut server = Capture::bind().await;
    let source = data(256 * KIB);
    let body = source.clone();
    server.serve(move |seen| ranged(&body, seen));
    let url = server.url("/f.bin");
    let hid = id(14);
    let msg = handoff(&hid, url.as_str(), Some(COOKIE), FOREIGN_REFERRER);
    assert!(accepted(&engine.handoff_message(&msg)));
    let offer = engine.handoffs().remove(0);
    assert_eq!(offer.site_host.as_deref(), Some("referrer-site.test"));
    assert_eq!(offer.source_browser, Some(SourceBrowser::Chrome));
    let boot = json!({ "browser": engine.browser_integration(), "handoffs": engine.handoffs() });
    let save = TempDir::new("handoff-leak");
    let token = probe_with(&engine, &url, &hid).await.unwrap();
    let item = add_token(&engine, &kit, token, save.path()).await.unwrap();
    wait_state(&kit, &item.id, DownloadState::Completed, LONG).await;
    let events: Vec<EngineEvent> = kit.sink.events().into_iter().map(|(_, e)| e).collect();
    let mut shown = serde_json::to_string(&(boot, &events, engine.downloads().await)).unwrap();
    assert!(shown.contains("referrer-site.test") && shown.contains("\"chrome\""));
    shown.push_str(&store_text(kit.data_dir.path()));
    for secret in [
        "handoff-cookie-value",
        "secret/page",
        "token=QQQ",
        "UniqueTestAgent",
    ] {
        assert!(!shown.contains(secret), "{secret} leaked");
    }
    engine.shutdown();
}

/// Every file of the data dir as text.
fn store_text(dir: &Path) -> String {
    let mut text = String::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            text.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    text
}
