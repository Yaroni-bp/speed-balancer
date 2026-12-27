//! Loopback `NetPlatform`: channels are 127.0.0.N source addresses, with scripted adapter changes,
//! default route, VPN flag and sparse-file marks.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sb_core::api::ChannelId;
use sb_core::channel::AdapterInfo;
use sb_core::netplan::IpFamily;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::sync::mpsc;

use super::ledger::Ledger;
use crate::net::lock;
use crate::platform::{Adapter, Counters, FileId, NetPlatform};

const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_TUNNEL: u32 = 131;
const VPN_ID: &str = "{00000000-0000-4000-8000-0000000000ff}";
const VPN_INDEX: u32 = 255;
const WATCH_CAPACITY: usize = 16;
const LISTEN_BACKLOG: i32 = 128;

#[derive(Debug, Clone)]
struct FakeChannel {
    id: ChannelId,
    n: u8,
    src: IpAddr,
    metered: bool,
}

/// Loopback `NetPlatform`: channel N binds sockets to 127.0.0.(N+1).
pub struct FakeNet {
    ledger: Arc<Ledger>,
    channels: Mutex<Vec<FakeChannel>>,
    watch_tx: Mutex<Option<mpsc::Sender<()>>>,
    default: Mutex<Option<ChannelId>>,
    sparse_marks: AtomicUsize,
    allow_loopback: AtomicBool,
    vpn: Mutex<bool>,
    hosts: Mutex<HashMap<String, Vec<IpAddr>>>,
    dialed: Mutex<Vec<SocketAddr>>,
}

impl FakeNet {
    pub fn new(ledger: Arc<Ledger>) -> Self {
        Self {
            ledger,
            channels: Mutex::new(Vec::new()),
            watch_tx: Mutex::new(None),
            default: Mutex::new(None),
            sparse_marks: AtomicUsize::new(0),
            allow_loopback: AtomicBool::new(true),
            vpn: Mutex::new(false),
            hosts: Mutex::default(),
            dialed: Mutex::default(),
        }
    }

    /// Adds channel `n` (GUID-shaped id); the first one becomes the default route channel.
    pub fn add_channel(&self, n: u8, public_ip: IpAddr) -> ChannelId {
        let id = format!("{{00000000-0000-4000-8000-{n:012x}}}");
        let src = IpAddr::V4(Ipv4Addr::new(127, 0, 0, n.saturating_add(1)));
        self.ledger.register(src, public_ip);
        lock(&self.default).get_or_insert_with(|| id.clone());
        let channel = FakeChannel {
            id: id.clone(),
            n,
            src,
            metered: false,
        };
        lock(&self.channels).push(channel);
        self.notify();
        id
    }

    pub fn channel_ids(&self) -> Vec<ChannelId> {
        lock(&self.channels).iter().map(|c| c.id.clone()).collect()
    }

    /// Loopback source address of a channel (what the server sees as peer IP).
    pub fn source_ip(&self, id: &str) -> Option<IpAddr> {
        lock(&self.channels)
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.src)
    }

    fn update(&self, id: &str, f: impl FnOnce(&Ledger, IpAddr)) {
        if let Some(src) = self.source_ip(id) {
            f(&self.ledger, src);
            self.notify();
        }
    }

    /// Unplugs the adapter: it leaves `adapters()`, binds fail, open connections break.
    pub fn kill(&self, id: &str) {
        self.update(id, |l, src| l.set_up(src, false));
    }

    pub fn revive(&self, id: &str) {
        self.update(id, |l, src| l.set_up(src, true));
    }

    /// Adapter stays up but the health endpoint and every download stop answering.
    pub fn set_internet(&self, id: &str, on: bool) {
        self.update(id, |l, src| l.set_internet(src, on));
    }

    pub fn set_public_ip(&self, id: &str, ip: IpAddr) {
        self.update(id, |l, src| l.set_public_ip(src, ip));
    }

    pub fn set_metered(&self, id: &str, metered: bool) {
        if let Some(c) = lock(&self.channels).iter_mut().find(|c| c.id == id) {
            c.metered = metered;
        }
    }

    pub fn set_default(&self, id: Option<ChannelId>) {
        *lock(&self.default) = id;
    }

    pub fn sparse_marks(&self) -> usize {
        self.sparse_marks.load(Ordering::Relaxed)
    }

    /// Turns the loopback exemption off, so the production destination rule applies.
    pub fn set_allow_loopback(&self, allow: bool) {
        self.allow_loopback.store(allow, Ordering::Relaxed);
    }

    /// Resolves `host` to these addresses instead of asking the system.
    pub fn set_host(&self, host: &str, ips: &[IpAddr]) {
        lock(&self.hosts).insert(host.to_owned(), ips.to_vec());
    }

    /// TCP connects so far to `ip`, whether or not they succeeded.
    pub fn dials_to(&self, ip: IpAddr) -> usize {
        lock(&self.dialed).iter().filter(|a| a.ip() == ip).count()
    }

    /// Brings a VPN tunnel adapter up or down (never a channel; sets `vpnActive`).
    pub fn set_vpn(&self, up: bool) {
        *lock(&self.vpn) = up;
        self.notify();
    }

    fn vpn_adapter() -> Adapter {
        Adapter {
            id: VPN_ID.to_owned(),
            info: AdapterInfo {
                if_type: IF_TYPE_TUNNEL,
                description: "Testkit VPN Tunnel".to_owned(),
                friendly_name: "VPN".to_owned(),
            },
            luid: VPN_INDEX.into(),
            if_index: VPN_INDEX,
            ipv4: Some(Ipv4Addr::new(10, 8, 0, 2)),
            ipv6: None,
            up: true,
        }
    }

    fn notify(&self) {
        if let Some(tx) = lock(&self.watch_tx).as_ref() {
            let _ = tx.try_send(());
        }
    }

    fn adapter(&self, c: &FakeChannel) -> Adapter {
        let ipv4 = match c.src {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        };
        Adapter {
            id: c.id.clone(),
            info: AdapterInfo {
                if_type: IF_TYPE_ETHERNET,
                description: "Testkit Ethernet Adapter".to_owned(),
                friendly_name: format!("Ethernet {}", c.n),
            },
            luid: u64::from(c.n),
            if_index: u32::from(c.n),
            ipv4,
            ipv6: None,
            up: true,
        }
    }
}

impl NetPlatform for FakeNet {
    fn adapters(&self) -> io::Result<Vec<Adapter>> {
        let channels = lock(&self.channels).clone();
        let mut adapters: Vec<Adapter> = channels
            .iter()
            .filter(|c| self.ledger.is_up(c.src))
            .map(|c| self.adapter(c))
            .collect();
        if *lock(&self.vpn) {
            adapters.push(Self::vpn_adapter());
        }
        Ok(adapters)
    }

    fn watch(&self) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel(WATCH_CAPACITY);
        *lock(&self.watch_tx) = Some(tx);
        rx
    }

    fn bind(&self, socket: &Socket, channel: &ChannelId, family: IpFamily) -> io::Result<()> {
        let src = self
            .source_ip(channel)
            .filter(|src| family == IpFamily::Ipv4 && self.ledger.is_up(*src))
            .ok_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))?;
        socket.bind(&SocketAddr::new(src, 0).into())
    }

    /// Loopback by design; only the channel's own address. Unix needs the reuse flag to bind a port
    /// with connections in TIME_WAIT; two listeners still conflict there.
    fn listen(&self, channel: &ChannelId, addr: SocketAddrV4) -> io::Result<TcpListener> {
        let own = IpAddr::V4(*addr.ip());
        if self.source_ip(channel) != Some(own) || !self.ledger.is_up(own) {
            return Err(io::ErrorKind::AddrNotAvailable.into());
        }
        let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&addr.into())?;
        socket.listen(LISTEN_BACKLOG)?;
        Ok(socket.into())
    }

    fn counters(&self, channel: &ChannelId) -> Option<Counters> {
        self.ledger.counters(self.source_ip(channel)?)
    }

    fn default_channel(&self) -> Option<ChannelId> {
        lock(&self.default).clone()
    }

    fn metered(&self, channel: &ChannelId) -> bool {
        lock(&self.channels)
            .iter()
            .any(|c| &c.id == channel && c.metered)
    }

    fn mark_sparse(&self, _file: &File) -> io::Result<()> {
        self.sparse_marks.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Device + inode: the same rename-proof identity the Windows volume serial + index gives.
    #[cfg(unix)]
    fn file_id(&self, file: &File) -> io::Result<FileId> {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        Ok(FileId {
            volume: meta.dev(),
            index: meta.ino(),
        })
    }

    #[cfg(not(unix))]
    fn file_id(&self, _file: &File) -> io::Result<FileId> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn allow_loopback(&self) -> bool {
        self.allow_loopback.load(Ordering::Relaxed)
    }

    fn host_addrs(&self, host: &str) -> Option<Vec<IpAddr>> {
        lock(&self.hosts).get(host).cloned()
    }

    fn dialing(&self, addr: SocketAddr) {
        lock(&self.dialed).push(addr);
    }
}
