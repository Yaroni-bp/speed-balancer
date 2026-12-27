//! T094 (FR-077): parts of one file from several links. A bad mirror is skipped with a note, a dead one
//! costs nothing but its connections, and none ever sees the cookies or validators of the main link.
#![cfg(feature = "testkit")]

mod http_support;

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use http_support::*;
use sb_core::api::{
    AddSource, DownloadAddReq, DownloadState, DownloadSummary, LinkProbeReq, MirrorSkipReason,
};
use sb_core::handoff::AppReply;
use sb_engine::Engine;
use sb_engine::testkit::{FILE_PATH, FileRequest, ServeMode, TempDir, TestServer, Testkit};
use serde_json::json;
use url::Url;

const CONNECTIONS: u8 = 4;
/// Slow enough that the run outlives the checks of its mirrors.
const PER_CONNECTION: u64 = 512 * KIB as u64;
const SOON: Duration = Duration::from_secs(20);

const SECOND: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 101));
const THIRD: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 102));
const FOURTH: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 103));

const HANDOFF_ID: &str = "3f2a1b0c-9d8e-4f7a-8b6c-000000000001";
const COOKIE: &str = "sid=main-link-only";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) UniqueTestAgent";
/// The first version a test server serves; mirrors serve the second one.
const MAIN_ETAG: &str = "\"v1\"";
const MIRROR_ETAG: &str = "\"v2\"";

async fn mirrored_engine(kit: &Testkit) -> Arc<Engine> {
    let mut config = kit.config();
    config.defaults.connections_per_channel = CONNECTIONS;
    config.defaults.use_mirrors = true;
    engine(kit, config).await
}

/// A second version, so its ETag and date are not those of the main server.
async fn mirror_server(kit: &Testkit, ip: IpAddr, file: Vec<u8>) -> TestServer {
    let server = kit.server_at(ip).await.unwrap();
    server.set_file(Vec::new());
    server.set_file(file);
    server.set_throttle(Some(PER_CONNECTION));
    server
}

fn serve_main(kit: &Testkit, file: &[u8]) {
    kit.server.set_file(file.to_vec());
    kit.server.set_throttle(Some(PER_CONNECTION));
}

/// Adds the main server's file with `mirrors`; `handoff` = the browser offer it came from.
async fn add_mirrored(
    engine: &Arc<Engine>,
    kit: &Testkit,
    mirrors: &[Url],
    (handoff, save): (Option<&str>, &Path),
) -> DownloadSummary {
    let probe = LinkProbeReq {
        url: kit.server.file_url().to_string(),
        handoff_id: handoff.map(str::to_owned),
    };
    let req = DownloadAddReq {
        source: AddSource::Http {
            token: engine.link_probe(probe).await.unwrap().token,
            mirrors: Some(mirrors.iter().map(Url::to_string).collect()),
        },
        save_dir: save.to_string_lossy().into_owned(),
        channel_ids: kit.channel_ids(),
    };
    engine.download_add(req).await.unwrap()
}

fn offer_from_browser(engine: &Arc<Engine>, url: &Url) {
    let msg = json!({
        "type": "handoff", "id": HANDOFF_ID, "url": url, "fileName": "file.bin", "sizeBytes": null,
        "referrer": "http://referrer-site.test/page", "userAgent": BROWSER_UA, "cookies": COOKIE,
        "via": "download",
    });
    let reply = engine.handoff_message(&serde_json::from_value(msg).unwrap());
    assert!(matches!(reply, AppReply::Accepted { .. }), "{reply:?}");
}

/// Waits until `download:changed` carries this note for the only mirror.
async fn wait_note(kit: &Testkit, id: &str, note: MirrorSkipReason) {
    let noted = || latest(kit, id).is_some_and(|s| s.mirrors[0].skip == Some(note));
    wait_until(SOON, noted).await;
}

async fn assert_completes(kit: &Testkit, id: &str, save: &Path, source: &[u8]) {
    kit.server.set_throttle(None);
    let done = wait_state(kit, id, DownloadState::Completed, LONG).await;
    assert_same_file(&save.join(&done.name), source);
}

/// Requests for a part, not the one-byte probe.
fn parts(requests: &[FileRequest]) -> usize {
    let part = |r: &&FileRequest| r.headers.get("range").is_some_and(|v| v != "bytes=0-0");
    requests.iter().filter(part).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mirror_of_another_size_is_skipped_with_a_note() {
    let kit = kit(1).await;
    let source = data(8 * MIB);
    serve_main(&kit, &source);
    let mirror = mirror_server(&kit, SECOND, data(8 * MIB + 1)).await;
    let engine = mirrored_engine(&kit).await;
    let save = TempDir::new("mirror-size");
    let links = [mirror.file_url()];
    let item = add_mirrored(&engine, &kit, &links, (None, save.path())).await;
    assert_eq!(item.mirrors[0].host, SECOND.to_string());
    assert_eq!(item.mirrors[0].skip, None);

    wait_note(&kit, &item.id, MirrorSkipReason::SizeMismatch).await;
    assert_completes(&kit, &item.id, save.path(), &source).await;
    assert_eq!(mirror.file_requests().len(), 1);
    engine.shutdown();
}

/// Mirrors that must not learn anything of main: one on its host, one that redirects to another
/// server, one that redirects back to its host.
struct Outsiders {
    away: TestServer,
    target: TestServer,
    back: TestServer,
}

fn on_main_host(kit: &Testkit, query: &str) -> Url {
    let mut url = kit.server.file_url();
    url.set_query(Some(query));
    url
}

/// Requests main's server got for the file with this query (`""` = the main link).
fn main_host_requests(kit: &Testkit, query: &str) -> Vec<FileRequest> {
    let mut requests = kit.server.file_requests();
    requests.retain(|r| r.target == format!("{FILE_PATH}{query}"));
    requests
}

impl Outsiders {
    async fn start(kit: &Testkit, file: &[u8]) -> Self {
        let target = mirror_server(kit, THIRD, file.to_vec()).await;
        let away = mirror_server(kit, SECOND, Vec::new()).await;
        away.redirect_to(target.file_url());
        let back = mirror_server(kit, FOURTH, Vec::new()).await;
        back.redirect_to(on_main_host(kit, "returned"));
        Self { away, target, back }
    }

    fn links(&self, kit: &Testkit) -> [Url; 3] {
        let same_host = on_main_host(kit, "copy");
        [same_host, self.away.file_url(), self.back.file_url()]
    }

    /// Mirror requests by the server they reached: main's host, the others.
    fn requests(&self, kit: &Testkit) -> (Vec<FileRequest>, Vec<FileRequest>) {
        let own_host = ["?copy", "?returned"].map(|q| main_host_requests(kit, q));
        let others = [&self.away, &self.back, &self.target].map(TestServer::file_requests);
        (own_host.concat(), others.concat())
    }

    fn all_send_parts(&self, kit: &Testkit) -> bool {
        parts(&main_host_requests(kit, "?copy")) > 0
            && parts(&main_host_requests(kit, "?returned")) > 0
            && parts(&self.target.file_requests()) > 0
    }
}

fn assert_nothing_of_main(own_host: &[FileRequest], others: &[FileRequest]) {
    for request in others {
        let if_range = request.headers.get("if-range");
        assert!(if_range.is_none_or(|v| v == MIRROR_ETAG), "{if_range:?}");
        let mut values = request.headers.values();
        assert!(!values.any(|v| v.contains(MAIN_ETAG)));
    }
    for request in others.iter().chain(own_host) {
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("referer"));
        assert_ne!(request.headers["user-agent"], BROWSER_UA);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mirror_gets_no_cookie_referer_or_validator_of_main() {
    let kit = kit(1).await;
    let source = data(16 * MIB);
    serve_main(&kit, &source);
    let mirrors = Outsiders::start(&kit, &source).await;
    let engine = mirrored_engine(&kit).await;
    offer_from_browser(&engine, &kit.server.file_url());
    let save = TempDir::new("mirror-headers");
    let from_browser = (Some(HANDOFF_ID), save.path());
    let item = add_mirrored(&engine, &kit, &mirrors.links(&kit), from_browser).await;

    wait_until(SOON, || mirrors.all_send_parts(&kit)).await;
    mirrors.target.set_throttle(None);
    assert_completes(&kit, &item.id, save.path(), &source).await;

    let main = main_host_requests(&kit, "");
    let with_cookie = |r: &FileRequest| r.headers.get("cookie").is_some_and(|c| c == COOKIE);
    assert!(main.iter().all(with_cookie) && parts(&main) > 0);
    let (own_host, others) = mirrors.requests(&kit);
    assert_nothing_of_main(&own_host, &others);
    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_parts_of_a_mirror_that_dies_come_from_main() {
    let kit = kit(1).await;
    let source = data(16 * MIB);
    serve_main(&kit, &source);
    let mirror = mirror_server(&kit, SECOND, source.clone()).await;
    let engine = mirrored_engine(&kit).await;
    let save = TempDir::new("mirror-dies");
    let links = [mirror.file_url()];
    let item = add_mirrored(&engine, &kit, &links, (None, save.path())).await;

    let sending = || mirror.transfers() > 0 && parts(&mirror.file_requests()) > 0;
    wait_until(SOON, sending).await;
    mirror.set_mode(ServeMode::Gone);
    mirror.drop_transfers();
    wait_note(&kit, &item.id, MirrorSkipReason::Failed).await;
    assert_completes(&kit, &item.id, save.path(), &source).await;
    engine.shutdown();
}
