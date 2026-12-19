//! One CONNECT: destination rule after DNS (R4, CF-1), channel choice, bound dial, counted relay.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use sb_core::api::ChannelId;
use sb_core::peers::Purpose;
use sb_core::socks::{SocksReply, Target, check_destination};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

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

/// Speed limits of one tunnel's download direction (remote → librqbit).
pub(super) struct Limit {
    gates: Option<RateGates>,
    traffic: AppTraffic,
}

impl Limit {
    /// Download tunnels count against the global limit too; seeding tunnels only their channel's (A22).
    pub(super) fn new(gates: Option<RateGates>, purpose: Purpose) -> Self {
        let traffic = match purpose {
            Purpose::Download => AppTraffic::Download,
            Purpose::Seed => AppTraffic::Seed,
        };
        Self { gates, traffic }
    }

    async fn pay(&self, channel: &ChannelId, bytes: u64) {
        if let Some(gates) = &self.gates {
            gates.acquire(channel, bytes, self.traffic).await;
        }
    }
}

/// Copies both directions until each side ends, `revoked` resolves or the channel reaches its data
/// cap; bytes are counted to the tunnel's channel as they pass. `early` is client data already
/// read after the handshake.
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
    let up = pump(client_rx, remote_tx, |n| guard.add_tx(n), None);
    let down_gate = Some((&limit, guard.channel()));
    let down = pump(remote_rx, client_tx, |n| guard.add_rx(n), down_gate);
    tokio::select! {
        _ = async { tokio::join!(up, down) } => {}
        () = revoked => tracing::debug!("seed tunnel closed: channel no longer allowed"),
        () = capped(&guard) => tracing::debug!("tunnel closed: channel at its data cap"),
    }
}

/// Resolves once the tunnel's channel is at its data cap.
async fn capped(guard: &TunnelGuard) {
    while !guard.capped() {
        tokio::time::sleep(CAP_POLL).await;
    }
}

/// `gate` is paid after each chunk, before the next read, so a limit slows the remote via TCP.
/// `count` returning `true` (data cap reached) ends the copy.
async fn pump(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    count: impl Fn(u64) -> bool,
    gate: Option<(&Limit, &ChannelId)>,
) {
    let mut buf = vec![0u8; RELAY_BUF];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if to.write_all(&buf[..n]).await.is_err() {
            break;
        }
        if count(n as u64) {
            break;
        }
        if let Some((limit, channel)) = gate {
            limit.pay(channel, n as u64).await;
        }
    }
    // Half-close so the other side sees EOF; an error here only means it is already gone.
    let _ = to.shutdown().await;
}
