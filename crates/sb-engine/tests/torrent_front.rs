//! T096 (FR-078, SEC-P6): incoming torrent peers are limited and checked before the local session is
//! contacted, counted to the accepting channel, cut at its cap, and gone after `close()`.
#![cfg(feature = "testkit")]

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use sb_core::api::ChannelId;
use sb_core::peers::{HANDSHAKE_LEN, InfoHash};
use sb_engine::ledger::Ledger;
use sb_engine::ratelimit::RateGates;
use sb_engine::socks::{
    ChannelTally, Front, FrontConfig, FrontLoad, FrontPolicy, FrontTiming, MAX_PER_IP, TunnelCuts,
    Tunnels,
};
use sb_engine::testkit::Testkit;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};

const WAIT: Duration = Duration::from_secs(5);
/// A limit the test does not expect to hit.
const LONG: Duration = Duration::from_secs(60);
const SHORT: Duration = Duration::from_millis(400);
const ACTIVE: InfoHash = [1; 20];
const PAUSED: InfoHash = [2; 20];
const UNKNOWN: InfoHash = [3; 20];
/// Below the Linux ephemeral range, so no outgoing connection takes it.
static NEXT_PORT: AtomicU16 = AtomicU16::new(21_000);

struct Policy {
    /// Info-hash → downloading.
    items: HashMap<InfoHash, bool>,
}

impl FrontPolicy for Policy {
    fn wants(&self, info_hash: &InfoHash) -> bool {
        self.items.get(info_hash).copied().unwrap_or(false)
    }

    fn accepts(&self, _channel: &ChannelId) -> bool {
        true
    }

    fn gates(&self) -> Option<RateGates> {
        None
    }
}

struct Rig {
    kit: Testkit,
    front: Front,
    tunnels: Arc<Tunnels>,
    ledger: Ledger,
    /// Stands for librqbit's loopback listener.
    local: TcpListener,
    channels: Vec<(ChannelId, Ipv4Addr)>,
    port: u16,
}

fn timing() -> FrontTiming {
    FrontTiming {
        handshake: LONG,
        local_connect: WAIT,
        cuts: TunnelCuts {
            after_local_close: LONG,
            write: LONG,
            idle: LONG,
        },
    }
}

fn new_front(kit: &Testkit, tunnels: &Arc<Tunnels>, timing: FrontTiming, port: u16) -> Front {
    let config = FrontConfig {
        platform: kit.net.clone(),
        policy: Arc::new(Policy {
            items: HashMap::from([(ACTIVE, true), (PAUSED, false)]),
        }),
        tunnels: tunnels.clone(),
        timing,
    };
    Front::new(config, port)
}

/// Two channels, both listening on the first free port, target ready.
async fn rig(timing: FrontTiming) -> Rig {
    let kit = Testkit::start(2).await.unwrap();
    let channels: Vec<(ChannelId, Ipv4Addr)> = kit
        .channel_ids()
        .into_iter()
        .map(|id| match kit.net.source_ip(&id) {
            Some(IpAddr::V4(ip)) => (id, ip),
            other => panic!("no IPv4 for a fake channel: {other:?}"),
        })
        .collect();
    let ledger = Ledger::default();
    let tunnels = Arc::new(Tunnels::with_ledger(ledger.clone()));
    let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let (front, port) = loop {
        let port = NEXT_PORT.fetch_add(1, Ordering::Relaxed);
        let front = new_front(&kit, &tunnels, timing, port);
        if front.listen(&channels) == channels.len() {
            break (front, port);
        }
    };
    front.start(local.local_addr().unwrap());
    Rig {
        kit,
        front,
        tunnels,
        ledger,
        local,
        channels,
        port,
    }
}

fn hello(info_hash: InfoHash) -> [u8; HANDSHAKE_LEN] {
    let mut bytes = [7; HANDSHAKE_LEN];
    bytes[..20].copy_from_slice(b"\x13BitTorrent protocol");
    bytes[28..48].copy_from_slice(&info_hash);
    bytes
}

impl Rig {
    fn addr(&self, channel: usize) -> SocketAddr {
        SocketAddr::from((self.channels[channel].1, self.port))
    }

    async fn peer(&self, channel: usize) -> TcpStream {
        TcpStream::connect(self.addr(channel)).await.unwrap()
    }

    /// A peer through its handshake, and the local side after it got exactly those 68 bytes.
    async fn tunnel(&self, channel: usize) -> (TcpStream, TcpStream) {
        let mut peer = self.peer(channel).await;
        peer.write_all(&hello(ACTIVE)).await.unwrap();
        let (mut local, _) = timeout(WAIT, self.local.accept()).await.unwrap().unwrap();
        let mut got = [0u8; HANDSHAKE_LEN];
        read_all(&mut local, &mut got).await;
        assert_eq!(got, hello(ACTIVE));
        (peer, local)
    }

    fn tally(&self, channel: usize) -> ChannelTally {
        let tallies = self.tunnels.snapshot();
        tallies
            .get(&self.channels[channel].0)
            .copied()
            .unwrap_or_default()
    }

    async fn wait_load(&self, connections: u32) {
        until(|| self.front.load().connections == connections).await;
    }

    async fn wait_no_load(&self) {
        until(|| self.front.load() == FrontLoad::default()).await;
        assert_eq!(self.tally(0).open + self.tally(1).open, 0);
    }

    async fn assert_local_never_contacted(&self) {
        let contact = timeout(Duration::from_millis(200), self.local.accept()).await;
        assert!(contact.is_err(), "the local session was contacted");
    }
}

async fn until(done: impl Fn() -> bool) {
    let poll = async {
        while !done() {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(WAIT, poll).await.expect("condition not reached");
}

async fn read_all(stream: &mut TcpStream, buf: &mut [u8]) {
    timeout(WAIT, stream.read_exact(buf))
        .await
        .expect("read timed out")
        .unwrap();
}

/// EOF or reset, and no byte before it.
async fn assert_closed(stream: &mut TcpStream) {
    let mut byte = [0u8; 1];
    let read = timeout(WAIT, stream.read(&mut byte)).await;
    assert_eq!(read.expect("still open").unwrap_or(0), 0, "got an answer");
}

/// Writes until the other side is gone.
async fn flood(stream: &mut TcpStream) -> io::Error {
    let chunk = [9u8; 16 * 1024];
    loop {
        if let Err(e) = stream.write_all(&chunk).await {
            return e;
        }
    }
}

#[tokio::test]
async fn refuses_wrong_hashes_and_prefixes_without_contacting_the_session() {
    let rig = rig(timing()).await;
    let mut encrypted = hello(ACTIVE);
    encrypted[0] = 0x55;
    for bytes in [hello(UNKNOWN), hello(PAUSED), encrypted] {
        let mut peer = rig.peer(0).await;
        peer.write_all(&bytes).await.unwrap();
        assert_closed(&mut peer).await;
    }
    rig.assert_local_never_contacted().await;
    rig.wait_no_load().await;
}

#[tokio::test]
async fn trickled_handshake_is_closed_at_the_deadline() {
    let rig = rig(FrontTiming {
        handshake: SHORT,
        ..timing()
    })
    .await;
    let (mut reader, mut writer) = rig.peer(0).await.into_split();
    let trickle = tokio::spawn(async move {
        for byte in hello(ACTIVE) {
            if writer.write_all(&[byte]).await.is_err() {
                return;
            }
            sleep(SHORT / 4).await;
        }
    });
    // All 68 bytes would take 17 deadlines; three are a generous margin for a slow machine.
    let closed = timeout(SHORT * 3, reader.read(&mut [0u8; 1])).await;
    assert_eq!(closed.expect("deadline was extended").unwrap_or(0), 0);
    trickle.abort();
    rig.assert_local_never_contacted().await;
    rig.wait_no_load().await;
}

#[tokio::test]
async fn fourth_connection_of_one_ip_is_closed_and_slots_come_back() {
    let rig = rig(timing()).await;
    let mut held = Vec::new();
    for _ in 0..MAX_PER_IP {
        held.push(rig.peer(0).await);
    }
    rig.wait_load(MAX_PER_IP).await;
    assert_closed(&mut rig.peer(0).await).await;
    held.pop();
    rig.wait_load(MAX_PER_IP - 1).await;
    let tunnel = rig.tunnel(0).await;
    drop((held, tunnel));
    rig.wait_no_load().await;
}

#[tokio::test]
async fn bytes_are_counted_to_the_accepting_channel_in_both_directions() {
    let rig = rig(timing()).await;
    let (mut peer, mut local) = rig.tunnel(1).await;
    peer.write_all(&[4; 1000]).await.unwrap();
    read_all(&mut local, &mut [0; 1000]).await;
    local.write_all(&[5; 300]).await.unwrap();
    read_all(&mut peer, &mut [0; 300]).await;
    let expected = ChannelTally {
        open: 1,
        rx_bytes: HANDSHAKE_LEN as u64 + 1000,
        tx_bytes: 300,
    };
    until(|| rig.tally(1) == expected).await;
    assert_eq!(rig.tally(0), ChannelTally::default());
    assert_eq!(rig.ledger.rx_tx(&rig.channels[1].0), (1068, 300));
}

#[tokio::test]
async fn tunnel_is_cut_at_the_data_cap() {
    const CAP: u64 = 100_000;
    /// One relay buffer: the chunk that crosses the cap still passes.
    const CHUNK: u64 = 32 * 1024;
    let rig = rig(timing()).await;
    let id = rig.channels[0].0.clone();
    rig.ledger.set_stops(&HashMap::from([(id.clone(), CAP)]));
    let (mut peer, mut local) = rig.tunnel(0).await;
    let drain = tokio::spawn(async move {
        let mut buf = vec![0u8; 16 * 1024];
        while local.read(&mut buf).await.is_ok_and(|n| n > 0) {}
    });
    timeout(WAIT, flood(&mut peer)).await.expect("not cut");
    timeout(WAIT, drain)
        .await
        .expect("local side open")
        .unwrap();
    rig.wait_no_load().await;
    let total = rig.ledger.total(&id);
    assert!((CAP..CAP + CHUNK).contains(&total), "passed {total} bytes");
    // The handshake alone hits a cap that is already reached.
    let mut late = rig.peer(0).await;
    late.write_all(&hello(ACTIVE)).await.unwrap();
    assert_closed(&mut late).await;
}

#[tokio::test]
async fn peer_that_stops_reading_loses_its_slot() {
    let mut timing = timing();
    timing.cuts.write = SHORT;
    let rig = rig(timing).await;
    let (_peer, mut local) = rig.tunnel(0).await;
    timeout(WAIT, flood(&mut local)).await.expect("not cut");
    rig.wait_no_load().await;
}

#[tokio::test]
async fn silent_peer_loses_its_slot() {
    let mut timing = timing();
    timing.cuts.idle = SHORT;
    let rig = rig(timing).await;
    let (mut peer, _local) = rig.tunnel(0).await;
    assert_closed(&mut peer).await;
    rig.wait_no_load().await;
}

#[tokio::test]
async fn silent_peer_loses_its_slot_while_the_session_keeps_sending() {
    let mut timing = timing();
    timing.cuts.idle = SHORT;
    let rig = rig(timing).await;
    let (mut peer, mut local) = rig.tunnel(0).await;
    let keep_alives = tokio::spawn(async move {
        while local.write_all(&[0; 4]).await.is_ok() {
            sleep(SHORT / 8).await;
        }
    });
    let drain = async { while peer.read(&mut [0u8; 64]).await.is_ok_and(|n| n > 0) {} };
    timeout(WAIT, drain).await.expect("not cut");
    timeout(WAIT, keep_alives)
        .await
        .expect("local side open")
        .unwrap();
    assert!(rig.tally(0).tx_bytes > 0, "the session sent nothing");
    rig.wait_no_load().await;
}

#[tokio::test]
async fn silent_peer_is_cut_soon_after_the_session_closes_its_side() {
    let mut timing = timing();
    timing.cuts.after_local_close = SHORT;
    let rig = rig(timing).await;
    let (_peer, local) = rig.tunnel(0).await;
    drop(local);
    rig.wait_no_load().await;
}

#[tokio::test]
async fn close_frees_the_port_and_ends_the_tunnels() {
    let rig = rig(timing()).await;
    let (mut peer, mut local) = rig.tunnel(0).await;
    let mut handshaking = rig.peer(1).await;
    rig.wait_load(2).await;
    rig.front.close().await;
    assert_eq!(rig.front.load(), FrontLoad::default());
    assert_eq!(rig.tally(0).open, 0);
    for stream in [&mut peer, &mut local, &mut handshaking] {
        assert_closed(stream).await;
    }
    for channel in 0..rig.channels.len() {
        let refused = TcpStream::connect(rig.addr(channel)).await.unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::ConnectionRefused);
    }
    assert_eq!(rig.front.listen(&rig.channels), 0, "a close is final");
    let next = new_front(&rig.kit, &rig.tunnels, timing(), rig.port);
    assert_eq!(next.listen(&rig.channels), rig.channels.len());
}
