//! The product's Wintun adapter (fixed GUID, `198.18.255.1/30`, ULA `fd53:4241::1/128` during a session)
//! via tun-rs, and the tokio I/O shim ipstack reads packets through (IPv6 is rejected there). `wintun.dll` is loaded by absolute path from the helper's own dir.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use std::{fmt, io};

use sb_core::ids::parse_guid;
use sb_core::netplan::{TUN_GUID, TUN_ULA};
use sb_core::reject::{self, Reply, TokenBucket};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tun_rs::{AsyncDevice, DeviceBuilder};
use winnet::elevate::WINTUN_DLL;
use winnet::routes;

/// TUN address (ARCHITECTURE §5); nothing is ever sent from it to the outside.
pub const TUN_ADDR: Ipv4Addr = Ipv4Addr::new(198, 18, 255, 1);
const TUN_PREFIX: u8 = 30;
/// Same value for the adapter and ipstack. Flows are re-dialed with normal sockets, so the TUN is
/// not bound by the links' 1500, and fewer, bigger packets cut userland stack work (net-merge).
pub const TUN_MTU: u16 = 9000;
const ADAPTER_NAME: &str = "Speed Balancer";

const RING_CAPACITY: u32 = 0x40_0000;
const ADDRESS_READY: Duration = Duration::from_secs(5);
const RELEASE_POLL: Duration = Duration::from_millis(50);
const RELEASE_TRIES: u32 = 40;
/// ICMPv6 unreachable replies per second (SECURITY.md R31); excess replies are dropped.
const ICMP_PER_SEC: u32 = 1000;
/// IPv6 packets answered in one read before yielding, so an IPv6 flood cannot starve IPv4.
const MAX_REJECTS_PER_POLL: usize = 64;
const IPV6_VERSION: u8 = 6;
const REJECT_REPORT_EVERY: Duration = Duration::from_secs(60);

/// Why the adapter could not be set up (for the log; carries no secrets).
#[derive(Debug)]
pub enum TunError {
    /// Wintun or tun-rs failed to create or configure the adapter.
    Create(io::Error),
    /// The opened adapter is not the one with the product GUID.
    Foreign,
    /// The adapter address did not pass duplicate address detection in time.
    Address(io::Error),
}

impl fmt::Display for TunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Create(e) => write!(f, "creating the adapter failed: {e}"),
            Self::Foreign => f.write_str("the opened adapter is not the product adapter"),
            Self::Address(e) => write!(f, "the adapter address did not become usable: {e}"),
        }
    }
}

/// A created adapter. Dropping the last device reference closes it, which removes the adapter.
pub struct Tun {
    device: Arc<AsyncDevice>,
    luid: u64,
}

impl Tun {
    /// Creates the adapter and waits for its address. Blocks: call via `spawn_blocking`.
    pub fn create(own_dir: &Path) -> Result<Self, TunError> {
        let dll = own_dir.join(WINTUN_DLL);
        let dll = dll
            .to_str()
            .ok_or_else(|| TunError::Create(io::Error::from(io::ErrorKind::InvalidInput)))?
            .to_owned();
        let guid =
            parse_guid(TUN_GUID).ok_or_else(|| TunError::Create(io::Error::other("guid")))?;
        let device = DeviceBuilder::new()
            .name(ADAPTER_NAME)
            .description(ADAPTER_NAME)
            .mtu(TUN_MTU)
            .ipv4(TUN_ADDR, TUN_PREFIX, None)
            .with(|o| {
                o.device_guid(guid)
                    .wintun_file(dll.clone())
                    .ring_capacity(RING_CAPACITY);
            })
            .build_async()
            .map_err(TunError::Create)?;
        let tun = Self::verify(device)?;
        routes::wait_address_ready(tun.luid, IpAddr::V4(TUN_ADDR), ADDRESS_READY)
            .map_err(TunError::Address)?;
        Ok(tun)
    }

    /// tun-rs opens an existing adapter with the same name instead of creating ours: only the
    /// adapter carrying the product GUID may get capture routes.
    fn verify(device: AsyncDevice) -> Result<Self, TunError> {
        let index = device.if_index().map_err(TunError::Create)?;
        match routes::product_tun_with_index(index).map_err(TunError::Create)? {
            Some(luid) => Ok(Self {
                device: Arc::new(device),
                luid,
            }),
            None => Err(TunError::Foreign),
        }
    }

    pub fn luid(&self) -> u64 {
        self.luid
    }

    /// Assigns the IPv6 ULA (source for the reject routes) and waits until it is usable. Blocks.
    pub fn add_ula(&self) -> io::Result<()> {
        routes::add_tun_ula(self.luid)?;
        routes::wait_address_ready(self.luid, IpAddr::V6(TUN_ULA), ADDRESS_READY)
    }

    /// The packet I/O; also starts the per-minute reject report, which ends with the `TunIo`.
    pub fn io(&self) -> TunIo {
        let stats = Arc::new(RejectStats::default());
        tokio::spawn(report_rejects(Arc::downgrade(&stats)));
        TunIo {
            device: Arc::clone(&self.device),
            icmp: TokenBucket::new(ICMP_PER_SEC, Instant::now()),
            stats,
        }
    }

    /// Waits briefly for the stopped packet loop to drop its reference, then closes the adapter.
    /// If something still holds it, the adapter goes away when the process exits.
    pub async fn close(self) {
        let mut device = self.device;
        for _ in 0..RELEASE_TRIES {
            match Arc::try_unwrap(device) {
                Ok(last) => return drop(last),
                Err(shared) => device = shared,
            }
            tokio::time::sleep(RELEASE_POLL).await;
        }
        tracing::warn!("adapter still referenced; it is removed at exit");
    }
}

/// One packet per read and per write, as ipstack expects from a TUN device. IPv6 never reaches
/// ipstack: it is answered here with a RST or ICMPv6 unreachable, written back into the TUN only.
pub struct TunIo {
    device: Arc<AsyncDevice>,
    icmp: TokenBucket,
    stats: Arc<RejectStats>,
}

impl TunIo {
    fn reject(&mut self, packet: &[u8]) {
        let (out, sent) = match reject::reply(packet) {
            Some(Reply::Rst(out)) => (out, &self.stats.rst),
            Some(Reply::Unreachable(out)) if self.icmp.allow(Instant::now()) => {
                (out, &self.stats.icmp)
            }
            Some(Reply::Unreachable(_)) => return count(&self.stats.dropped),
            None => return,
        };
        // A full ring drops the reply; the app's own retry or timeout covers it.
        if self.device.try_send(&out).is_ok() {
            count(sent);
        }
    }
}

/// IPv6 reject replies since the last report (SECURITY.md §5).
#[derive(Default)]
struct RejectStats {
    rst: AtomicU64,
    icmp: AtomicU64,
    /// ICMPv6 replies the token bucket refused.
    dropped: AtomicU64,
}

impl RejectStats {
    /// One line with counts only (never addresses), and only when something happened.
    fn report(&self) {
        let take = |c: &AtomicU64| c.swap(0, Ordering::Relaxed);
        let (rst, icmp, dropped) = (take(&self.rst), take(&self.icmp), take(&self.dropped));
        if rst | icmp | dropped != 0 {
            tracing::warn!(rst, icmp, dropped, "ipv6 rejects in the last minute");
        }
    }
}

fn count(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Reports every minute until the packet loop drops its `TunIo`.
async fn report_rejects(stats: Weak<RejectStats>) {
    let start = tokio::time::Instant::now() + REJECT_REPORT_EVERY;
    let mut tick = tokio::time::interval_at(start, REJECT_REPORT_EVERY);
    loop {
        tick.tick().await;
        let Some(stats) = stats.upgrade() else {
            return;
        };
        stats.report();
    }
}

fn is_ipv6(packet: &[u8]) -> bool {
    packet.first().is_some_and(|b| b >> 4 == IPV6_VERSION)
}

impl AsyncRead for TunIo {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        for _ in 0..MAX_REJECTS_PER_POLL {
            let space = buf.initialize_unfilled();
            let n = ready!(this.device.poll_recv(cx, space))?;
            if is_ipv6(&space[..n]) {
                this.reject(&space[..n]);
                continue;
            }
            buf.advance(n);
            return Poll::Ready(Ok(()));
        }
        // An IPv6 flood must not starve IPv4: yield and come back. Returning 0 bytes would be EOF.
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

impl AsyncWrite for TunIo {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.device.poll_send(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
