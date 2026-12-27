//! Front for incoming torrent peers (FR-078, ARCHITECTURE §18.9): one listener per channel address,
//! limits, a checked handshake, then a counted tunnel to the local torrent session.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_core::api::ChannelId;
use sb_core::peers::{HANDSHAKE_LEN, InfoHash, Purpose, parse_handshake};
use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::timeout;

use super::accounting::{TunnelGuard, Tunnels};
use super::tunnel::{self, TunnelCuts};
use crate::net::lock;
use crate::platform::NetPlatform;
use crate::ratelimit::RateGates;

/// Handshakes included; librqbit itself allows 128 peers per torrent.
pub const MAX_INCOMING: u32 = 64;
pub const MAX_PER_IP: u32 = 3;
pub const MAX_HANDSHAKES: u32 = 32;
/// For the whole 68 bytes; trickled bytes do not extend it.
pub const PEER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// Connect to the local session, the checked 68 bytes included.
pub const LOCAL_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
pub const LOCAL_CLOSED_LINGER: Duration = Duration::from_secs(10);
pub const WRITE_STALL: Duration = Duration::from_secs(30);
pub const IDLE_TUNNEL: Duration = Duration::from_secs(5 * 60);
/// Back-off after a failed accept, so the loop neither ends nor spins.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(50);
const REFUSAL_LOG_EVERY: Duration = Duration::from_secs(60);

/// What the front asks the engine; answers come from memory only (S6-5).
pub trait FrontPolicy: Send + Sync + 'static {
    /// The info-hash belongs to an item in state `downloading`.
    fn wants(&self, info_hash: &InfoHash) -> bool;
    /// The channel may carry a new download tunnel now; asked while the tunnel is registered.
    fn accepts(&self, channel: &ChannelId) -> bool;
    /// Speed limits for the bytes a peer sends.
    fn gates(&self) -> Option<RateGates>;
}

/// Time limits of one incoming connection; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct FrontTiming {
    pub handshake: Duration,
    pub local_connect: Duration,
    pub cuts: TunnelCuts,
}

impl Default for FrontTiming {
    fn default() -> Self {
        Self {
            handshake: PEER_HANDSHAKE_TIMEOUT,
            local_connect: LOCAL_CONNECT_TIMEOUT,
            cuts: TunnelCuts {
                after_local_close: LOCAL_CLOSED_LINGER,
                write: WRITE_STALL,
                idle: IDLE_TUNNEL,
            },
        }
    }
}

pub struct FrontConfig {
    pub platform: Arc<dyn NetPlatform>,
    pub policy: Arc<dyn FrontPolicy>,
    pub tunnels: Arc<Tunnels>,
    pub timing: FrontTiming,
}

/// Why a connection was closed; only counts per reason are logged (S6-7).
#[derive(Debug, Clone, Copy)]
enum Refusal {
    Total,
    PerIp,
    Handshakes,
    Handshake,
    InfoHash,
    Channel,
    Local,
}

const REFUSAL_KINDS: usize = Refusal::Local as usize + 1;

#[derive(Default)]
struct Refusals {
    counts: [u32; REFUSAL_KINDS],
    logged: Option<Instant>,
}

impl Refusals {
    fn note(&mut self, reason: Refusal) {
        self.counts[reason as usize] += 1;
        if self
            .logged
            .is_some_and(|at| at.elapsed() < REFUSAL_LOG_EVERY)
        {
            return;
        }
        self.logged = Some(Instant::now());
        let [
            total,
            per_ip,
            handshakes,
            handshake,
            info_hash,
            channel,
            local,
        ] = std::mem::take(&mut self.counts);
        tracing::debug!(
            total,
            per_ip,
            handshakes,
            handshake,
            info_hash,
            channel,
            local,
            "incoming peers refused"
        );
    }
}

/// Connections held right now, for tests.
#[cfg(any(test, feature = "testkit"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrontLoad {
    pub connections: u32,
    pub handshakes: u32,
    pub ips: usize,
}

#[derive(Default)]
struct Counts {
    total: u32,
    handshakes: u32,
    per_ip: HashMap<IpAddr, u32>,
}

/// One connection's place in every limit; dropping it gives the places back.
struct Slot {
    counts: Arc<Mutex<Counts>>,
    ip: IpAddr,
    handshaking: bool,
}

impl Slot {
    fn take(counts: &Arc<Mutex<Counts>>, ip: IpAddr) -> Result<Self, Refusal> {
        let mut held = lock(counts);
        if held.total >= MAX_INCOMING {
            return Err(Refusal::Total);
        }
        if held.handshakes >= MAX_HANDSHAKES {
            return Err(Refusal::Handshakes);
        }
        if held.per_ip.get(&ip).is_some_and(|n| *n >= MAX_PER_IP) {
            return Err(Refusal::PerIp);
        }
        held.total += 1;
        held.handshakes += 1;
        *held.per_ip.entry(ip).or_default() += 1;
        Ok(Self {
            counts: counts.clone(),
            ip,
            handshaking: true,
        })
    }

    fn handshake_done(&mut self) {
        if std::mem::take(&mut self.handshaking) {
            lock(&self.counts).handshakes -= 1;
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.handshake_done();
        let mut held = lock(&self.counts);
        held.total -= 1;
        if let Some(n) = held.per_ip.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                held.per_ip.remove(&self.ip);
            }
        }
    }
}

struct Listening {
    ip: Ipv4Addr,
    task: AbortHandle,
}

/// Everything a close ends: accept loops and connections share the set, so one shutdown awaits both.
#[derive(Default)]
struct Open {
    listeners: HashMap<ChannelId, Listening>,
    tasks: JoinSet<()>,
}

struct Shared {
    config: FrontConfig,
    port: u16,
    /// `None` once closed: nothing starts after that.
    open: Mutex<Option<Open>>,
    /// The local session; listeners hold their peers in the backlog until it is known.
    target: watch::Sender<Option<SocketAddr>>,
    counts: Arc<Mutex<Counts>>,
    refusals: Mutex<Refusals>,
}

/// The front on one port. Closing is final: opening again takes a new `Front`.
pub struct Front {
    shared: Arc<Shared>,
    /// A second `close()` waits here until the first one has freed the port.
    closing: tokio::sync::Mutex<()>,
}

impl fmt::Debug for Front {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Front").finish_non_exhaustive()
    }
}

impl Front {
    /// Opens nothing yet; see `listen` and `start`.
    pub fn new(config: FrontConfig, port: u16) -> Self {
        let shared = Shared {
            config,
            port,
            open: Mutex::new(Some(Open::default())),
            target: watch::Sender::new(None),
            counts: Arc::default(),
            refusals: Mutex::default(),
        };
        Self {
            shared: Arc::new(shared),
            closing: tokio::sync::Mutex::default(),
        }
    }

    /// Makes the listeners match `wanted` and returns how many are open; a failed bind is tried again
    /// on the next call. Open tunnels stay. Call it inside the runtime.
    pub fn listen(&self, wanted: &[(ChannelId, Ipv4Addr)]) -> usize {
        let mut open = lock(&self.shared.open);
        let Some(open) = open.as_mut() else {
            return 0;
        };
        open.listeners.retain(|id, listening| {
            let keep = wanted.iter().any(|(w, ip)| w == id && *ip == listening.ip);
            if !keep {
                listening.task.abort();
                tracing::info!(channel = %id, "incoming peers: listener closed");
            }
            keep
        });
        for (id, ip) in wanted {
            if open.listeners.contains_key(id) {
                continue;
            }
            let Ok(listener) = self.shared.bind(id, *ip) else {
                continue;
            };
            let accepting = accept_loop(listener, id.clone(), self.shared.clone());
            let task = open.tasks.spawn(accepting);
            open.listeners
                .insert(id.clone(), Listening { ip: *ip, task });
            tracing::info!(channel = %id, "incoming peers: listener open");
        }
        open.listeners.len()
    }

    /// Starts accepting; checked peers go to `target`. Without effect after a close.
    pub fn start(&self, target: SocketAddr) {
        self.shared.target.send_replace(Some(target));
    }

    /// Ends every listener and tunnel; returns when the port is free.
    pub async fn close(&self) {
        let _closing = self.closing.lock().await;
        let open = lock(&self.shared.open).take();
        if let Some(mut open) = open {
            open.tasks.shutdown().await;
            tracing::info!("incoming peers: closed");
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn load(&self) -> FrontLoad {
        let held = lock(&self.shared.counts);
        FrontLoad {
            connections: held.total,
            handshakes: held.handshakes,
            ips: held.per_ip.len(),
        }
    }
}

/// The tasks hold `Shared`, so the set must be taken out for them to end.
impl Drop for Front {
    fn drop(&mut self) {
        drop(lock(&self.shared.open).take());
    }
}

impl Shared {
    fn bind(&self, channel: &ChannelId, ip: Ipv4Addr) -> io::Result<TcpListener> {
        let addr = SocketAddrV4::new(ip, self.port);
        let listener = self.config.platform.listen(channel, addr)?;
        listener.set_nonblocking(true)?;
        TcpListener::from_std(listener)
    }

    fn refuse(&self, reason: Refusal) {
        lock(&self.refusals).note(reason);
    }

    /// The limits are taken here, before a task exists; over one of them the peer is dropped at once.
    fn admit(self: &Arc<Self>, peer: TcpStream, ip: IpAddr, channel: &ChannelId) {
        // Reset on close: no closing connection may keep the port busy after `close()`.
        if SockRef::from(&peer)
            .set_linger(Some(Duration::ZERO))
            .is_err()
        {
            return;
        }
        let slot = match Slot::take(&self.counts, ip) {
            Ok(slot) => slot,
            Err(reason) => return self.refuse(reason),
        };
        let mut open = lock(&self.open);
        if let Some(open) = open.as_mut() {
            while open.tasks.try_join_next().is_some() {}
            open.tasks
                .spawn(serve(peer, slot, channel.clone(), self.clone()));
        }
    }

    /// Handshake → tunnel guard of the accepting channel → local session, which gets the checked bytes.
    async fn connect(
        &self,
        peer: &mut TcpStream,
        slot: &mut Slot,
        channel: &ChannelId,
    ) -> Result<(TcpStream, TunnelGuard), Refusal> {
        let timing = &self.config.timing;
        let mut hello = [0u8; HANDSHAKE_LEN];
        let read = timeout(timing.handshake, peer.read_exact(&mut hello)).await;
        if !matches!(read, Ok(Ok(_))) {
            return Err(Refusal::Handshake);
        }
        slot.handshake_done();
        let info_hash = parse_handshake(&hello).ok_or(Refusal::Handshake)?;
        let policy = &self.config.policy;
        if !policy.wants(&info_hash) {
            return Err(Refusal::InfoHash);
        }
        let guard = self
            .config
            .tunnels
            .open(|_| policy.accepts(channel).then(|| channel.clone()))
            .ok_or(Refusal::Channel)?;
        let local = timeout(timing.local_connect, self.dial_local(&hello)).await;
        let Ok(Ok(local)) = local else {
            return Err(Refusal::Local);
        };
        if guard.add_rx(HANDSHAKE_LEN as u64) {
            return Err(Refusal::Channel);
        }
        Ok((local, guard))
    }

    async fn dial_local(&self, hello: &[u8]) -> io::Result<TcpStream> {
        let target = *self.target.borrow();
        let target = target.ok_or(io::ErrorKind::NotConnected)?;
        let mut local = TcpStream::connect(target).await?;
        local.write_all(hello).await?;
        Ok(local)
    }
}

async fn accept_loop(listener: TcpListener, channel: ChannelId, shared: Arc<Shared>) {
    let mut target = shared.target.subscribe();
    if target.wait_for(Option::is_some).await.is_err() {
        return;
    }
    loop {
        match listener.accept().await {
            Ok((peer, from)) => shared.admit(peer, from.ip(), &channel),
            Err(_) => tokio::time::sleep(ACCEPT_BACKOFF).await,
        }
    }
}

async fn serve(mut peer: TcpStream, mut slot: Slot, channel: ChannelId, shared: Arc<Shared>) {
    let (local, guard) = match shared.connect(&mut peer, &mut slot, &channel).await {
        Ok(tunnel) => tunnel,
        Err(reason) => return shared.refuse(reason),
    };
    let config = &shared.config;
    let limit =
        tunnel::Limit::new(config.policy.gates(), Purpose::Download).with_cuts(config.timing.cuts);
    let never_revoked = std::future::pending();
    tunnel::relay((local, Vec::new()), (peer, guard), limit, never_revoked).await;
}
