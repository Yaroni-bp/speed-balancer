//! T097 (FR-078, S6-8 … S6-10): the `torrentIncoming` switch opens and closes the port, the torrent
//! session is replaced under running items, and nothing listens when it must not. DHT off, no
//! reachable tracker.
#![cfg(feature = "testkit")]

mod http_support;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use http_support::{engine, latest, listed, pause, wait_until, wait_until_async};
use sb_core::api::{
    AddSource, DownloadAddReq, DownloadState, DownloadSummary, ErrorCode, SessionMode,
    SessionStartReq, Settings, SettingsUpdateReq, TorrentIncoming, TorrentIncomingState,
    TorrentInspectCancelReq, TorrentInspectReq, TorrentSource,
};
use sb_engine::Engine;
use sb_engine::platform::EngineEvent;
use sb_engine::store::Store;
use sb_engine::testkit::{TempDir, Testkit, fast_timing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(20);
const HANDSHAKE_LEN: usize = 68;
/// The magnet's tracker (TEST-NET-3), only counted: the fake channels dial from loopback addresses,
/// so the kernel refuses the connect and nothing leaves the container.
const TRACKER_IP: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 77);
const INSPECT_ID: &str = "00000000-0000-4000-8000-00000000abcd";
const OLD_SETTINGS: &str = r#"{"version":1,"settings":{"language":"en","theme":"light","downloadDir":"C:\\Downloads","mode":"appOnly","balancing":"compatible","maxActiveDownloads":3,"keepSeeding":true},"sessionWasActive":false}"#;

/// Synthetic single-file `.torrent` (`name` has 7 characters): one 16 KiB piece, no trackers.
fn torrent(name: &str) -> Vec<u8> {
    format!(
        "d4:infod6:lengthi16384e4:name7:{name}12:piece lengthi16384e6:pieces20:{}ee",
        "a".repeat(20)
    )
    .into_bytes()
}

struct Rig {
    kit: Testkit,
    engine: Arc<Engine>,
    save: TempDir,
}

impl Rig {
    async fn start() -> Self {
        let kit = Testkit::start(2).await.unwrap();
        let mut config = kit.config().with_timing(fast_timing());
        // `update_settings` validates every field; torrents here use their own `save_dir`.
        config.defaults.download_dir = "C:\\Downloads".to_owned();
        let engine = engine(&kit, config).await;
        engine.set_torrent_dht(false);
        let save = TempDir::new("torrent-incoming");
        Self { kit, engine, save }
    }

    async fn add(&self, name: &str) -> DownloadSummary {
        let meta = self.engine.torrent_inspect_bytes(&torrent(name)).await;
        let meta = meta.unwrap();
        let req = DownloadAddReq {
            source: AddSource::Torrent {
                token: meta.token,
                file_indexes: vec![0],
            },
            save_dir: self.save.path().to_string_lossy().into_owned(),
            channel_ids: Vec::new(),
        };
        self.engine.download_add(req).await.unwrap()
    }

    async fn switch(&self, on: bool) {
        let req = SettingsUpdateReq {
            torrent_incoming: Some(on),
            ..Default::default()
        };
        self.engine.update_settings(req).await.unwrap();
    }

    async fn wait_status(&self, state: TorrentIncomingState) -> TorrentIncoming {
        wait_until(WAIT, || self.engine.torrent_incoming().state == state).await;
        self.engine.torrent_incoming()
    }

    async fn listening_port(&self) -> u16 {
        let status = self.wait_status(TorrentIncomingState::Listening).await;
        status.port.expect("listening without a port")
    }

    fn front_addrs(&self, port: u16) -> Vec<SocketAddr> {
        let ids = self.kit.channel_ids();
        ids.iter()
            .filter_map(|id| self.kit.net.source_ip(id))
            .map(|ip| SocketAddr::new(ip, port))
            .collect()
    }

    async fn assert_port_closed(&self, port: u16) {
        for addr in self.front_addrs(port) {
            assert!(refuses(addr).await, "the port is open");
        }
    }

    /// A peer comes in on every channel and librqbit answers its handshake through the front.
    async fn assert_answers(&self, port: u16, info_hash: &str) {
        for addr in self.front_addrs(port) {
            wait_until_async(WAIT, || answers(addr, info_hash)).await;
        }
    }

    /// Switches on, then off while the session is being replaced; returns the chosen port.
    async fn switch_off_during_the_restart(&self) -> u16 {
        self.switch(true).await;
        // The port is saved right before the old session stops, which takes over 1 s.
        let saved = || async { self.saved_port().await.is_some() };
        wait_until_async(WAIT, saved).await;
        self.switch(false).await;
        self.saved_port().await.expect("the port was dropped")
    }

    async fn assert_kept(&self, item: &DownloadSummary, state: DownloadState) {
        assert_eq!(listed(&self.engine, &item.id).await.state, state);
        let held = self.engine.testkit_torrent_paused(&hash_of(item)).await;
        assert_eq!(held, Some(state == DownloadState::Paused));
    }

    async fn saved_port(&self) -> Option<u16> {
        let store = self.engine.store();
        store.load_settings(&Settings::default()).await.torrent_port
    }
}

fn hash_of(item: &DownloadSummary) -> String {
    item.torrent.as_ref().unwrap().info_hash.clone()
}

async fn refuses(addr: SocketAddr) -> bool {
    TcpStream::connect(addr).await.is_err()
}

fn hello(info_hash: &str) -> [u8; HANDSHAKE_LEN] {
    let mut bytes = [0; HANDSHAKE_LEN];
    bytes[..20].copy_from_slice(b"\x13BitTorrent protocol");
    for (i, byte) in bytes[28..48].iter_mut().enumerate() {
        *byte = u8::from_str_radix(&info_hash[i * 2..i * 2 + 2], 16).unwrap();
    }
    bytes[48..].fill(b'x');
    bytes
}

async fn answers(addr: SocketAddr, info_hash: &str) -> bool {
    let hello = hello(info_hash);
    let talk = async {
        let mut peer = TcpStream::connect(addr).await.ok()?;
        peer.write_all(&hello).await.ok()?;
        let mut answer = [0; HANDSHAKE_LEN];
        peer.read_exact(&mut answer).await.ok()?;
        Some(answer[28..48] == hello[28..48])
    };
    matches!(timeout(Duration::from_secs(2), talk).await, Ok(Some(true)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_opens_nothing_and_switching_off_closes_both_listeners() {
    let rig = Rig::start().await;
    let item = rig.add("one.bin").await;
    assert_eq!(rig.engine.torrent_incoming(), TorrentIncoming::default());
    assert_eq!(rig.engine.testkit_torrent_listen_addr().await, None);
    assert_eq!(rig.saved_port().await, None, "no port is chosen while off");

    rig.switch(true).await;
    let port = rig.listening_port().await;
    assert!((20_000..=44_999).contains(&port));
    assert_eq!(rig.saved_port().await, Some(port));
    let local = rig.engine.testkit_torrent_listen_addr().await.unwrap();
    assert_eq!(local.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    rig.assert_answers(port, &hash_of(&item)).await;

    rig.switch(false).await;
    rig.assert_port_closed(port).await;
    wait_until_async(WAIT, || refuses(local)).await;
    let off = rig.wait_status(TorrentIncomingState::Off).await;
    assert_eq!(off.port, Some(port), "the port is kept for the next time");
    let gone = || async { rig.engine.testkit_torrent_listen_addr().await.is_none() };
    wait_until_async(WAIT, gone).await;
    rig.assert_port_closed(port).await;
    rig.engine.shutdown();
}

/// Every state the item was reported in.
fn states(kit: &Testkit, id: &str) -> Vec<DownloadState> {
    let events = kit.sink.events().into_iter();
    let mut states: Vec<DownloadState> = events
        .filter_map(|(_, e)| match e {
            EngineEvent::DownloadChanged(s) if s.id == id => Some(s.state),
            _ => None,
        })
        .collect();
    states.dedup();
    states
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quick_toggles_keep_the_port_the_torrents_and_the_socks_server() {
    let rig = Rig::start().await;
    let active = rig.add("one.bin").await;
    let paused = rig.add("two.bin").await;
    pause(&rig.engine, &paused.id).await;
    let seed_proxy = rig.engine.testkit_seed_proxy_url().await;
    assert!(seed_proxy.is_some());

    let port = rig.switch_off_during_the_restart().await;
    rig.assert_port_closed(port).await;
    rig.switch(true).await;
    assert_eq!(rig.listening_port().await, port);
    rig.assert_answers(port, &hash_of(&active)).await;
    let first = rig.engine.testkit_torrent_listen_addr().await.unwrap();

    rig.switch(false).await;
    rig.switch(true).await;
    rig.assert_answers(port, &hash_of(&active)).await;
    let last = rig.engine.testkit_torrent_listen_addr().await.unwrap();
    assert!(first == last || refuses(first).await, "two sessions run");

    rig.assert_kept(&active, DownloadState::Downloading).await;
    rig.assert_kept(&paused, DownloadState::Paused).await;
    assert_eq!(
        states(&rig.kit, &active.id),
        [DownloadState::Downloading],
        "no state change was reported"
    );
    assert_eq!(rig.engine.testkit_seed_proxy_url().await, seed_proxy);
    rig.engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn magnet_in_progress_goes_on_in_the_new_session() {
    let rig = Rig::start().await;
    let uri = format!(
        "magnet:?xt=urn:btih:{}&tr=http%3A%2F%2F{TRACKER_IP}%3A9%2Fannounce",
        "ab".repeat(20)
    );
    let req = TorrentInspectReq {
        inspect_id: INSPECT_ID.to_owned(),
        source: TorrentSource::Magnet { uri },
    };
    let engine = rig.engine.clone();
    let magnet = tokio::spawn(async move { engine.torrent_inspect(req).await });
    let dials = || rig.kit.net.dials_to(IpAddr::V4(TRACKER_IP));
    wait_until(WAIT, || dials() > 0).await;
    let before = dials();

    rig.switch(true).await;
    rig.listening_port().await;
    wait_until(WAIT, || dials() > before).await;
    assert!(
        !magnet.is_finished(),
        "the fetch ended with the old session"
    );

    let cancel = TorrentInspectCancelReq {
        inspect_id: INSPECT_ID.to_owned(),
    };
    rig.engine.torrent_inspect_cancel(cancel).unwrap();
    let ended = timeout(WAIT, magnet).await.unwrap().unwrap();
    assert_eq!(ended.unwrap_err().code, ErrorCode::MetadataCancelled);
    rig.engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_listening_start_falls_back_to_outgoing_only() {
    let rig = Rig::start().await;
    let item = rig.add("one.bin").await;
    rig.engine.testkit_fail_incoming_start(true);
    rig.switch(true).await;
    let failed = rig.wait_status(TorrentIncomingState::Failed).await;
    let port = failed.port.unwrap();
    rig.assert_port_closed(port).await;
    assert_eq!(rig.engine.testkit_torrent_listen_addr().await, None);
    assert!(rig.engine.torrent_in_session(&hash_of(&item)).await);
    let state = latest(&rig.kit, &item.id).map(|s| s.state);
    assert_eq!(state, Some(DownloadState::Downloading));
    assert!(
        rig.engine.settings().torrent_incoming,
        "the setting stays on"
    );

    rig.engine.testkit_fail_incoming_start(false);
    rig.switch(false).await;
    rig.switch(true).await;
    assert_eq!(rig.listening_port().await, port);
    rig.assert_answers(port, &hash_of(&item)).await;
    rig.engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn system_wide_start_closes_the_port_before_the_helper_runs() {
    let rig = Rig::start().await;
    let item = rig.add("one.bin").await;
    rig.switch(true).await;
    let port = rig.listening_port().await;
    rig.assert_answers(port, &hash_of(&item)).await;
    let session = rig.engine.testkit_torrent_listen_addr().await;

    rig.engine.session_stop().await.unwrap();
    rig.kit.system.set_start_delay(Duration::from_secs(2));
    let starting = {
        let engine = rig.engine.clone();
        let req = SessionStartReq {
            mode: SessionMode::SystemWide,
            confirm_vpn: false,
        };
        tokio::spawn(async move { engine.session_start(req).await })
    };
    let launched = || rig.kit.system.calls().iter().any(|c| c == "start");
    wait_until(WAIT, launched).await;
    assert!(!starting.is_finished());
    rig.assert_port_closed(port).await;
    rig.wait_status(TorrentIncomingState::SystemWide).await;
    starting.await.unwrap().unwrap();
    rig.assert_port_closed(port).await;
    let kept = rig.engine.testkit_torrent_listen_addr().await;
    assert_eq!(kept, session, "the torrent session is not restarted");

    rig.engine.session_stop().await.unwrap();
    assert_eq!(rig.listening_port().await, port);
    rig.assert_answers(port, &hash_of(&item)).await;
    rig.engine.shutdown();
}

#[tokio::test]
async fn stored_values_load_as_off_and_no_port_unless_valid() {
    let load = |body: String| async move {
        let dir = TempDir::new("incoming-settings");
        let store = Store::open(dir.path().to_owned()).await.unwrap();
        std::fs::write(dir.path().join("settings.json"), body).unwrap();
        let file = store.load_settings(&Settings::default()).await;
        assert!(file.settings.keep_seeding, "the other settings are kept");
        file
    };
    let old = load(OLD_SETTINGS.to_owned()).await;
    assert!(!old.settings.torrent_incoming);
    assert_eq!(old.torrent_port, None);

    for (stored, port) in [
        ("20000", Some(20_000)),
        ("44999", Some(44_999)),
        ("19999", None),
        ("45000", None),
        ("70000", None),
        ("\"x\"", None),
        ("null", None),
    ] {
        let field = format!(r#""torrentPort":{stored},"sessionWasActive""#);
        let file = load(OLD_SETTINGS.replace("\"sessionWasActive\"", &field)).await;
        assert_eq!(file.torrent_port, port, "{stored}");
    }
}
