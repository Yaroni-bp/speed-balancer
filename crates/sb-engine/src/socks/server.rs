//! Loopback listener: tunnel limit, 10 s handshake, mandatory RFC 1929 auth, then one task per tunnel.
//! The username picks the tunnel policy: `sb` = download session, `seed` = seeding session (v2).

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use sb_core::api::ChannelId;
use sb_core::ipc::Token;
use sb_core::peers::Purpose;
use sb_core::socks::{
    AUTH_OK, Credentials, METHOD_SELECTED, SocksReply, Target, parse_auth, parse_greeting,
    parse_request, success_reply,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::{JoinHandle, JoinSet};

use super::accounting::Tunnels;
use super::tunnel;
use crate::error::EngineError;
use crate::ids;
use crate::net::Dialer;
use crate::ratelimit::RateGates;

/// Fixed and public (contracts/socks5-internal.md); the password is the secret.
pub const USERNAME: &str = "sb";
/// The seeding session's username (same password); its tunnels never use metered channels.
pub const SEED_USERNAME: &str = "seed";
pub const MAX_TUNNELS: usize = 512;
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const PASSWORD_BYTES: usize = 16;
/// Largest greeting + auth + request is well below this; more means a misbehaving client.
const MAX_HANDSHAKE_BUF: usize = 1024;
const READ_CHUNK: usize = 512;
/// Back-off after a failed accept (e.g. out of file handles) so the loop never spins.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(50);

/// What the server asks the engine for each tunnel.
pub trait TunnelPolicy: Send + Sync + 'static {
    /// Channel for a new tunnel given the open tunnels per channel; `None` → reply `0x01`.
    fn pick(&self, open: &HashMap<ChannelId, u32>) -> Option<ChannelId>;
    /// This PC's own adapter address: refused like loopback, so local services stay unreachable.
    fn is_own_address(&self, ip: IpAddr) -> bool;
    /// Channel for a `seed` tunnel; the default refuses (fail closed, no fallback).
    fn pick_seed(&self, _open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        None
    }
    /// Whether an open `seed` tunnel may stay on `channel`; asked on every `recheck_seed`.
    fn keeps_seed(&self, _channel: &ChannelId) -> bool {
        false
    }
    /// Speed limits for the download direction (L11/L03); none by default.
    fn gates(&self) -> Option<RateGates> {
        None
    }
}

pub struct SocksConfig {
    pub dialer: Dialer,
    pub policy: Arc<dyn TunnelPolicy>,
    pub tunnels: Arc<Tunnels>,
}

struct Ctx {
    config: SocksConfig,
    password: String,
    permits: Arc<Semaphore>,
    recheck: watch::Receiver<()>,
}

/// A running server; dropping it stops the listener and every tunnel.
pub struct SocksServer {
    addr: SocketAddr,
    password: String,
    recheck: watch::Sender<()>,
    task: JoinHandle<()>,
}

/// Never prints the password.
impl fmt::Debug for SocksServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SocksServer")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

impl SocksServer {
    /// Binds `127.0.0.1:0` with a fresh random password.
    pub async fn start(config: SocksConfig) -> Result<Self, EngineError> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
        let addr = listener.local_addr()?;
        let password = ids::random_hex(PASSWORD_BYTES)?;
        let (recheck, recheck_rx) = watch::channel(());
        let ctx = Arc::new(Ctx {
            config,
            password: password.clone(),
            permits: Arc::new(Semaphore::new(MAX_TUNNELS)),
            recheck: recheck_rx,
        });
        let task = tokio::spawn(accept_loop(listener, ctx));
        Ok(Self {
            addr,
            password,
            recheck,
            task,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Secret: for the librqbit config and tests only, never for logs.
    pub fn password(&self) -> &str {
        &self.password
    }

    /// `socks5://sb:<pass>@127.0.0.1:<port>`; secret, never logged.
    pub fn proxy_url(&self) -> String {
        format!("socks5://{USERNAME}:{}@{}", self.password, self.addr)
    }

    /// `socks5://seed:<pass>@127.0.0.1:<port>`; secret, never logged.
    pub fn seed_proxy_url(&self) -> String {
        format!("socks5://{SEED_USERNAME}:{}@{}", self.password, self.addr)
    }

    /// Every open `seed` tunnel asks `keeps_seed` again and closes on `false`.
    pub fn recheck_seed(&self) {
        self.recheck.send_replace(());
    }
}

impl Drop for SocksServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Dropping the loop's `JoinSet` (abort) ends every open tunnel with it.
async fn accept_loop(listener: TcpListener, ctx: Arc<Ctx>) {
    let mut conns = JoinSet::new();
    loop {
        while conns.try_join_next().is_some() {}
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(_) => {
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            }
        };
        let Ok(permit) = ctx.permits.clone().try_acquire_owned() else {
            tracing::debug!("socks tunnel limit reached");
            continue;
        };
        conns.spawn(serve(stream, ctx.clone(), permit));
    }
}

async fn serve(mut client: TcpStream, ctx: Arc<Ctx>, _permit: OwnedSemaphorePermit) {
    let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(&mut client, &ctx.password));
    let (target, early, purpose) = match handshake.await {
        Ok(Ok(done)) => done,
        Ok(Err(reply)) => return refuse(&mut client, reply).await,
        Err(_) => return,
    };
    let (remote, guard) = match tunnel::open(&ctx.config, target, purpose).await {
        Ok(opened) => opened,
        Err(reply) => return refuse(&mut client, reply).await,
    };
    let Ok(bound) = remote.local_addr() else {
        return refuse(&mut client, SocksReply::GeneralFailure).await;
    };
    if client.write_all(&success_reply(bound)).await.is_err() {
        return;
    }
    let revoked = revoked(purpose, ctx.clone(), guard.channel().clone());
    let limit = tunnel::Limit::new(ctx.config.policy.gates(), purpose);
    tunnel::relay((client, early), (remote, guard), limit, revoked).await;
}

/// Resolves when a `seed` tunnel's channel no longer qualifies; never for download tunnels.
async fn revoked(purpose: Purpose, ctx: Arc<Ctx>, channel: ChannelId) {
    if purpose == Purpose::Seed {
        let mut recheck = ctx.recheck.clone();
        while recheck.changed().await.is_ok() {
            if !ctx.config.policy.keeps_seed(&channel) {
                return;
            }
        }
    }
    std::future::pending::<()>().await;
}

async fn refuse(client: &mut TcpStream, reply: SocksReply) {
    let bytes = reply.bytes();
    if !bytes.is_empty() {
        let _ = client.write_all(&bytes).await;
    }
}

/// Greeting → auth → CONNECT request. Returns the target, any bytes the client sent after it
/// and the purpose its username stands for.
async fn handshake(
    client: &mut TcpStream,
    password: &str,
) -> Result<(Target, Vec<u8>, Purpose), SocksReply> {
    let mut buf = Vec::new();
    read_msg(client, &mut buf, |b| {
        Ok(parse_greeting(b)?.map(|len| ((), len)))
    })
    .await?;
    send(client, &METHOD_SELECTED).await?;
    let creds = read_msg(client, &mut buf, |b| {
        Ok(parse_auth(b)?.map(|p| (p.value, p.len)))
    })
    .await?;
    let Some(purpose) = authorized(&creds, password) else {
        tracing::warn!("socks auth failed");
        return Err(SocksReply::AuthFailed);
    };
    send(client, &AUTH_OK).await?;
    let target = read_msg(client, &mut buf, |b| {
        Ok(parse_request(b)?.map(|p| (p.value, p.len)))
    })
    .await?;
    Ok((target, buf, purpose))
}

/// The usernames are public; the password is compared in constant time (`Token::ct_eq`).
/// Any other username is refused.
fn authorized(creds: &Credentials, password: &str) -> Option<Purpose> {
    let given = String::from_utf8(creds.password.clone()).ok()?;
    let name = creds.username.as_slice();
    let purpose = if name == USERNAME.as_bytes() {
        Purpose::Download
    } else if name == SEED_USERNAME.as_bytes() {
        Purpose::Seed
    } else {
        return None;
    };
    Token(given).ct_eq(password).then_some(purpose)
}

async fn send(client: &mut TcpStream, bytes: &[u8]) -> Result<(), SocksReply> {
    client.write_all(bytes).await.map_err(|_| SocksReply::Close)
}

/// Reads until `parse` yields a message; its bytes are removed from `buf`, the rest stays.
async fn read_msg<T>(
    client: &mut TcpStream,
    buf: &mut Vec<u8>,
    parse: impl Fn(&[u8]) -> Result<Option<(T, usize)>, SocksReply>,
) -> Result<T, SocksReply> {
    loop {
        if let Some((value, len)) = parse(buf)? {
            buf.drain(..len);
            return Ok(value);
        }
        if buf.len() >= MAX_HANDSHAKE_BUF {
            return Err(SocksReply::Close);
        }
        let mut chunk = [0u8; READ_CHUNK];
        match client.read(&mut chunk).await {
            Ok(0) | Err(_) => return Err(SocksReply::Close),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}
