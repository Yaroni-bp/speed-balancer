//! T009 SOCKS5 acceptance: loopback bind, mandatory auth, destination rule after DNS (CF-1),
//! BIND refused, tunnel limit, handshake timeout, bytes counted to the chosen channel.
#![cfg(feature = "testkit")]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sb_core::api::ChannelId;
use sb_engine::net::Dialer;
use sb_engine::socks::{MAX_TUNNELS, SocksConfig, SocksServer, TunnelPolicy, Tunnels, USERNAME};
use sb_engine::testkit::Testkit;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

const REP_OK: u8 = 0x00;
const REP_GENERAL: u8 = 0x01;
const REP_NOT_ALLOWED: u8 = 0x02;
const REP_CMD_UNSUPPORTED: u8 = 0x07;
const IO_WAIT: Duration = Duration::from_secs(3);

/// Always picks one channel (or none); reports a fixed set of own addresses.
struct FixedPolicy {
    channel: Option<ChannelId>,
    own: Vec<IpAddr>,
}

impl TunnelPolicy for FixedPolicy {
    fn pick(&self, _open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        self.channel.clone()
    }

    fn is_own_address(&self, ip: IpAddr) -> bool {
        self.own.contains(&ip)
    }
}

struct Rig {
    kit: Testkit,
    server: SocksServer,
    tunnels: Arc<Tunnels>,
}

async fn rig(channel: Option<usize>, own: Vec<IpAddr>) -> Rig {
    let kit = Testkit::start(2).await.unwrap();
    let ids = kit.channel_ids();
    let tunnels = Arc::new(Tunnels::default());
    let config = SocksConfig {
        dialer: Dialer::new(kit.net.clone()),
        policy: Arc::new(FixedPolicy {
            channel: channel.map(|i| ids[i].clone()),
            own,
        }),
        tunnels: tunnels.clone(),
    };
    let server = SocksServer::start(config).await.unwrap();
    Rig {
        kit,
        server,
        tunnels,
    }
}

async fn read_n(stream: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    tokio::time::timeout(IO_WAIT, stream.read_exact(&mut buf))
        .await
        .expect("read timed out")
        .expect("read failed");
    buf
}

async fn assert_closed(stream: &mut TcpStream) {
    let mut byte = [0u8; 1];
    let n = tokio::time::timeout(IO_WAIT, stream.read(&mut byte))
        .await
        .expect("connection still open")
        .unwrap_or(0);
    assert_eq!(n, 0, "expected EOF");
}

/// Greeting + user/pass auth; returns the stream ready for a request.
async fn authed(server: &SocksServer, password: &str) -> (TcpStream, Vec<u8>) {
    let mut stream = TcpStream::connect(server.addr()).await.unwrap();
    stream.write_all(&[5, 1, 2]).await.unwrap();
    assert_eq!(read_n(&mut stream, 2).await, vec![5, 2]);
    let mut auth = vec![1, USERNAME.len() as u8];
    auth.extend(USERNAME.as_bytes());
    auth.push(password.len() as u8);
    auth.extend(password.as_bytes());
    stream.write_all(&auth).await.unwrap();
    let status = read_n(&mut stream, 2).await;
    (stream, status)
}

fn connect_ip(addr: SocketAddr) -> Vec<u8> {
    let mut req = vec![5, 1, 0];
    match addr.ip() {
        IpAddr::V4(ip) => req.extend([1].into_iter().chain(ip.octets())),
        IpAddr::V6(ip) => req.extend([4].into_iter().chain(ip.octets())),
    }
    req.extend(addr.port().to_be_bytes());
    req
}

fn connect_domain(host: &str, port: u16) -> Vec<u8> {
    let mut req = vec![5, 1, 0, 3, host.len() as u8];
    req.extend(host.as_bytes());
    req.extend(port.to_be_bytes());
    req
}

/// Sends a request on a fresh authed connection; returns the 10-byte reply.
async fn request(rig: &Rig, req: &[u8]) -> (TcpStream, Vec<u8>) {
    let (mut stream, status) = authed(&rig.server, rig.server.password()).await;
    assert_eq!(status, vec![1, 0]);
    stream.write_all(req).await.unwrap();
    let reply = read_n(&mut stream, 10).await;
    (stream, reply)
}

/// A non-loopback address of this host (no packet is sent by a UDP connect).
async fn host_ip() -> IpAddr {
    let udp = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    udp.connect("192.0.2.1:9").await.unwrap();
    let ip = udp.local_addr().unwrap().ip();
    assert!(
        !ip.is_loopback() && !ip.is_unspecified(),
        "no host IP: {ip}"
    );
    ip
}

/// Echo server on the host IP; records the peer address of each connection.
async fn echo_server(ip: IpAddr) -> (SocketAddr, Arc<Mutex<Vec<SocketAddr>>>) {
    let listener = TcpListener::bind(SocketAddr::new(ip, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let peers = Arc::new(Mutex::new(Vec::new()));
    let seen = peers.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, peer)) = listener.accept().await {
            seen.lock().unwrap().push(peer);
            tokio::spawn(async move {
                let (mut rx, mut tx) = stream.split();
                let _ = tokio::io::copy(&mut rx, &mut tx).await;
            });
        }
    });
    (addr, peers)
}

#[tokio::test]
async fn listens_on_loopback_only_and_requires_user_pass() {
    let rig = rig(Some(0), Vec::new()).await;
    assert_eq!(rig.server.addr().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(rig.server.password().len(), 32, "16 random bytes as hex");
    assert!(!format!("{:?}", rig.server).contains(rig.server.password()));

    let mut no_auth = TcpStream::connect(rig.server.addr()).await.unwrap();
    no_auth.write_all(&[5, 1, 0]).await.unwrap();
    assert_eq!(read_n(&mut no_auth, 2).await, vec![5, 0xFF]);
    assert_closed(&mut no_auth).await;

    let wrong = "0".repeat(32);
    let (mut bad, status) = authed(&rig.server, &wrong).await;
    assert_eq!(status, vec![1, 1]);
    assert_closed(&mut bad).await;

    let (mut short, status) = authed(&rig.server, "x").await;
    assert_eq!(status, vec![1, 1]);
    assert_closed(&mut short).await;
}

#[tokio::test]
async fn loopback_and_numeric_loopback_domains_are_refused() {
    let rig = rig(Some(0), Vec::new()).await;
    let (_, reply) = request(&rig, &connect_ip("127.0.0.1:80".parse().unwrap())).await;
    assert_eq!(reply[1], REP_NOT_ALLOWED);
    let (_, reply) = request(&rig, &connect_ip("[::ffff:127.0.0.1]:80".parse().unwrap())).await;
    assert_eq!(reply[1], REP_NOT_ALLOWED);
    let (_, reply) = request(&rig, &connect_ip("169.254.1.1:80".parse().unwrap())).await;
    assert_eq!(reply[1], REP_NOT_ALLOWED);
    for host in ["localhost", "127.1", "2130706433"] {
        let (_, reply) = request(&rig, &connect_domain(host, 80)).await;
        assert_eq!(reply[1], REP_NOT_ALLOWED, "{host}");
    }
    assert!(rig.tunnels.snapshot().is_empty(), "no tunnel was opened");
}

#[tokio::test]
async fn own_address_is_refused_and_bind_is_unsupported() {
    let ip = host_ip().await;
    let (echo, _) = echo_server(ip).await;
    let rig = rig(Some(0), vec![ip]).await;
    let (_, reply) = request(&rig, &connect_ip(echo)).await;
    assert_eq!(reply[1], REP_NOT_ALLOWED);
    let IpAddr::V4(v4) = ip else {
        panic!("host IP is IPv4 in the test container")
    };
    let mapped = SocketAddr::new(IpAddr::V6(v4.to_ipv6_mapped()), echo.port());
    let (_, reply) = request(&rig, &connect_ip(mapped)).await;
    assert_eq!(reply[1], REP_NOT_ALLOWED, "IPv4-mapped own address");

    let mut bind = connect_ip("203.0.113.5:80".parse().unwrap());
    bind[1] = 2;
    let (_, reply) = request(&rig, &bind).await;
    assert_eq!(reply[1], REP_CMD_UNSUPPORTED);
}

#[tokio::test]
async fn no_channel_is_a_general_failure() {
    let ip = host_ip().await;
    let (echo, _) = echo_server(ip).await;
    let rig = rig(None, Vec::new()).await;
    let (_, reply) = request(&rig, &connect_ip(echo)).await;
    assert_eq!(reply[1], REP_GENERAL);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tunnel_bytes_count_to_the_chosen_channel() {
    let ip = host_ip().await;
    let (echo, peers) = echo_server(ip).await;
    let rig = rig(Some(1), Vec::new()).await;
    let ids = rig.kit.channel_ids();
    let (mut stream, reply) = request(&rig, &connect_ip(echo)).await;
    assert_eq!(reply[1], REP_OK);
    let payload = vec![0x5a_u8; 10_000];
    stream.write_all(&payload).await.unwrap();
    assert_eq!(read_n(&mut stream, payload.len()).await, payload);

    let source = rig.kit.net.source_ip(&ids[1]).unwrap();
    assert_eq!(
        peers.lock().unwrap()[0].ip(),
        source,
        "dialed out of channel 1"
    );
    let tally = rig.tunnels.snapshot();
    let chosen = tally[&ids[1]];
    assert_eq!(
        (chosen.open, chosen.rx_bytes, chosen.tx_bytes),
        (1, 10_000, 10_000)
    );
    assert!(!tally.contains_key(&ids[0]));
    drop(stream);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.tunnels.snapshot()[&ids[1]].open, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn more_than_512_tunnels_are_refused() {
    let rig = rig(Some(0), Vec::new()).await;
    let mut held = Vec::with_capacity(MAX_TUNNELS);
    for _ in 0..MAX_TUNNELS {
        held.push(TcpStream::connect(rig.server.addr()).await.unwrap());
    }
    let mut extra = TcpStream::connect(rig.server.addr()).await.unwrap();
    assert_closed(&mut extra).await;
    let mut byte = [0u8; 1];
    let still_open =
        tokio::time::timeout(Duration::from_millis(300), held[0].read(&mut byte)).await;
    assert!(still_open.is_err(), "the first 512 stay open");
}

#[tokio::test]
async fn handshake_longer_than_10s_is_closed() {
    let rig = rig(Some(0), Vec::new()).await;
    let mut slow = TcpStream::connect(rig.server.addr()).await.unwrap();
    slow.write_all(&[5]).await.unwrap();
    let mut byte = [0u8; 1];
    let early = tokio::time::timeout(Duration::from_secs(9), slow.read(&mut byte)).await;
    assert!(early.is_err(), "closed before 10 s");
    assert_closed(&mut slow).await;
}
