//! One CONNECT: destination rule after DNS (R4, CF-1), channel choice, bound dial, counted relay.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sb_core::api::ChannelId;
use sb_core::peers::Purpose;
use sb_core::socks::{SocksReply, Target, check_destination};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use super::accounting::TunnelGuard;
use super::server::SocksConfig;
use crate::error::EngineError;
use crate::ratelimit::{AppTraffic, RateGates};

const RELAY_BUF: usize = 32 * 1024;
/// An idle tunnel on a channel that reached its cap is closed within this (NFR: ≤ 2 s).
const CAP_POLL: Duration = Duration::from_millis(250);

/// Dials the target through the picked channel; the guard keeps the tunnel in the counts.
pub(super) async fn open(
    config: &SocksConfig,
    target: Target,
    purpose: Purpose,
) -> Result<(TcpStream, TunnelGuard), SocksReply> {
    let addrs = allowed_addrs(config, target).await?;
    let policy = &config.policy;
    let guard = config
        .tunnels
        .open(|open| match purpose {
            Purpose::Download => policy.pick(open),
            Purpose::Seed => policy.pick_seed(open),
        })
        .ok_or(SocksReply::GeneralFailure)?;
    for addr in addrs {
        match config.dialer.connect(guard.channel(), addr).await {
            Ok(stream) => return Ok((stream, guard)),
            Err(EngineError::BindFailed) => return Err(SocksReply::GeneralFailure),
            Err(_) => {}
        }
    }
    Err(SocksReply::ConnectionRefused)
}

/// Every resolved address must pass the rule and not be this PC's own address; only those exact
/// addresses are dialed (no second resolution, so DNS rebinding cannot swap them).
async fn allowed_addrs(
    config: &SocksConfig,
    target: Target,
) -> Result<Vec<SocketAddr>, SocksReply> {
    let resolved: Vec<SocketAddr> = match target {
        Target::Addr(addr) => vec![addr],
        Target::Domain { host, port } => tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|_| SocksReply::HostUnreachable)?
            .collect(),
    };
    if resolved.is_empty() {
        return Err(SocksReply::HostUnreachable);
    }
    let allowed: Vec<SocketAddr> = resolved
        .into_iter()
        .filter(|addr| check_destination(*addr).is_ok())
        .filter(|addr| !is_own(config, addr.ip()))
        .collect();
    if allowed.is_empty() {
        tracing::debug!("socks destination rejected");
        return Err(SocksReply::NotAllowed);
    }
    Ok(allowed)
}

/// Also in IPv4-mapped/-compatible IPv6 form, the same normalisation `check_destination` uses.
fn is_own(config: &SocksConfig, ip: IpAddr) -> bool {
    let embedded = match ip {
        IpAddr::V6(v6) => v6.to_ipv4().map(IpAddr::V4),
        IpAddr::V4(_) => None,
    };
    config.policy.is_own_address(ip) || embedded.is_some_and(|v4| config.policy.is_own_address(v4))
}

/// When both sides of an incoming tunnel are cut (§18.9), so no peer can hold its slot for free.
#[derive(Debug, Clone, Copy)]
pub struct TunnelCuts {
    /// Time left for the peer after the local side closed.
    pub after_local_close: Duration,
    /// Longest one chunk may take to be written to either side.
    pub write: Duration,
    /// Longest time without a byte from the peer; waiting for a speed limit is not counted.
    pub idle: Duration,
}

/// Speed limits of one tunnel's download direction (remote → librqbit), and its cuts if it has any.
pub(super) struct Limit {
    gates: Option<RateGates>,
    traffic: AppTraffic,
    cuts: Option<TunnelCuts>,
}

impl Limit {
    /// Download tunnels count against the global limit too; seeding tunnels only their channel's (A22).
    pub(super) fn new(gates: Option<RateGates>, purpose: Purpose) -> Self {
        let traffic = match purpose {
            Purpose::Download => AppTraffic::Download,
            Purpose::Seed => AppTraffic::Seed,
        };
        Self {
            gates,
            traffic,
            cuts: None,
        }
    }

    /// For incoming peers only; SOCKS tunnels have no cuts.
    pub(super) fn with_cuts(mut self, cuts: TunnelCuts) -> Self {
        self.cuts = Some(cuts);
        self
    }

    async fn pay(&self, channel: &ChannelId, bytes: u64) {
        if let Some(gates) = &self.gates {
            gates.acquire(channel, bytes, self.traffic).await;
        }
    }
}

/// Sees what both copies of one tunnel do and tells when to cut it; without cuts it never does.
struct Watchdog {
    cuts: Option<TunnelCuts>,
    moved: Notify,
    paying: AtomicBool,
    write_stalled: Notify,
    local_closed: Notify,
}

impl Watchdog {
    fn new(cuts: Option<TunnelCuts>) -> Self {
        Self {
            cuts,
            moved: Notify::new(),
            paying: AtomicBool::new(false),
            write_stalled: Notify::new(),
            local_closed: Notify::new(),
        }
    }

    async fn write(&self, to: &mut (impl AsyncWrite + Unpin), chunk: &[u8]) -> io::Result<()> {
        let Some(cuts) = self.cuts else {
            return to.write_all(chunk).await;
        };
        let written = timeout(cuts.write, to.write_all(chunk)).await;
        written.unwrap_or_else(|_| {
            self.write_stalled.notify_one();
            Err(io::ErrorKind::TimedOut.into())
        })
    }

    /// The idle time starts again once the limit is paid, before `paying` stops protecting it.
    async fn pay(&self, (limit, channel): (&Limit, &ChannelId), bytes: u64) {
        self.paying.store(true, Ordering::Release);
        limit.pay(channel, bytes).await;
        self.moved.notify_one();
        self.paying.store(false, Ordering::Release);
    }

    /// Resolves when both sides must be cut.
    async fn tripped(&self) {
        let Some(cuts) = self.cuts else {
            return std::future::pending().await;
        };
        tokio::select! {
            () = self.write_stalled.notified() => {}
            () = self.idle(cuts.idle) => {}
            () = async {
                self.local_closed.notified().await;
                sleep(cuts.after_local_close).await;
            } => {}
        }
    }

    async fn idle(&self, limit: Duration) {
        while timeout(limit, self.moved.notified()).await.is_ok()
            || self.paying.load(Ordering::Acquire)
        {}
    }
}

/// Copies both directions until each side ends, `revoked` resolves, the channel reaches its data cap
/// or a cut of `limit` trips; bytes are counted to the tunnel's channel as they pass. `early` is
/// client data already read after the handshake.
pub(super) async fn relay(
    (client, early): (TcpStream, Vec<u8>),
    (remote, guard): (TcpStream, TunnelGuard),
    limit: Limit,
    revoked: impl Future<Output = ()>,
) {
    let (client_rx, client_tx) = client.into_split();
    let (remote_rx, mut remote_tx) = remote.into_split();
    if !early.is_empty() {
        if remote_tx.write_all(&early).await.is_err() {
            return;
        }
        if guard.add_tx(early.len() as u64) {
            return;
        }
    }
    let watchdog = Watchdog::new(limit.cuts);
    let up = async {
        pump((client_rx, remote_tx), |n| guard.add_tx(n), None, &watchdog).await;
        watchdog.local_closed.notify_one();
    };
    let down_gate = Some((&limit, guard.channel()));
    let down = pump(
        (remote_rx, client_tx),
        |n| guard.add_rx(n),
        down_gate,
        &watchdog,
    );
    tokio::select! {
        _ = async { tokio::join!(up, down) } => {}
        () = revoked => tracing::debug!("seed tunnel closed: channel no longer allowed"),
        () = capped(&guard) => tracing::debug!("tunnel closed: channel at its data cap"),
        () = watchdog.tripped() => {}
    }
}

/// Resolves once the tunnel's channel is at its data cap.
async fn capped(guard: &TunnelGuard) {
    while !guard.capped() {
        sleep(CAP_POLL).await;
    }
}

/// `gate` is set only for remote → client; it is paid after each chunk, before the next read, so a
/// limit slows the remote via TCP.
/// `count` returning `true` (data cap reached) ends the copy.
async fn pump(
    (mut from, mut to): (impl AsyncRead + Unpin, impl AsyncWrite + Unpin),
    count: impl Fn(u64) -> bool,
    gate: Option<(&Limit, &ChannelId)>,
    watchdog: &Watchdog,
) {
    let mut buf = vec![0u8; RELAY_BUF];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        // Only bytes from the remote count, so local keep-alives never hold a silent peer's slot.
        if gate.is_some() {
            watchdog.moved.notify_one();
        }
        if watchdog.write(&mut to, &buf[..n]).await.is_err() {
            break;
        }
        if count(n as u64) {
            break;
        }
        if let Some(gate) = gate {
            watchdog.pay(gate, n as u64).await;
        }
    }
    // Half-close so the other side sees EOF; an error here only means it is already gone.
    let _ = to.shutdown().await;
}
