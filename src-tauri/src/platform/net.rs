//! `NetPlatform` via winnet. `adapters()` (every rescan) refreshes a cache, so `bind`, `counters` and
//! `default_channel`, which run per connection or per tick, never repeat the adapter walk.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sb_core::api::ChannelId;
use sb_core::netplan::IpFamily;
use sb_engine::platform::{Adapter, Counters, FileId, NetPlatform};
use socket2::Socket;
use tokio::sync::mpsc;
use winnet::adapters::{self, WatchGuard};

/// A pending rescan signal is enough; more would only repeat the same scan.
const WATCH_CAPACITY: usize = 4;

#[derive(Debug, Clone, Copy)]
struct Entry {
    luid: u64,
    v4_index: u32,
    v6_index: u32,
    /// Own address of a channel; `None` for VPN adapters, which never listen.
    listen_ip: Option<Ipv4Addr>,
}

#[derive(Default)]
struct Cache {
    adapters: HashMap<ChannelId, Entry>,
    default: Option<ChannelId>,
}

#[derive(Default)]
pub struct WinNet {
    cache: Mutex<Cache>,
    /// Keeps the OS change callback registered for the app's lifetime.
    watch: Mutex<Option<WatchGuard>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn to_engine(a: adapters::Adapter) -> Adapter {
    let up = a.ipv4.is_some() || a.ipv6.is_some();
    Adapter {
        id: a.guid,
        info: a.info,
        luid: a.luid,
        if_index: a.if_index,
        ipv4: a.ipv4,
        ipv6: a.ipv6,
        up,
    }
}

impl WinNet {
    fn entry(&self, channel: &str) -> Option<Entry> {
        lock(&self.cache).adapters.get(channel).copied()
    }
}

impl NetPlatform for WinNet {
    /// Channels (physical with a gateway) and VPN adapters (they only feed the VPN warning).
    fn adapters(&self) -> io::Result<Vec<Adapter>> {
        let listed: Vec<adapters::Adapter> = adapters::list()?
            .into_iter()
            .filter(|a| a.is_channel() || a.vpn)
            .collect();
        let default_luid = adapters::default_route_luid().ok().flatten();
        let mut cache = Cache::default();
        for a in &listed {
            let entry = Entry {
                luid: a.luid,
                v4_index: a.if_index,
                v6_index: a.ipv6_if_index,
                listen_ip: a.ipv4.filter(|_| a.is_channel()),
            };
            cache.adapters.insert(a.guid.clone(), entry);
            if Some(a.luid) == default_luid {
                cache.default = Some(a.guid.clone());
            }
        }
        *lock(&self.cache) = cache;
        Ok(listed.into_iter().map(to_engine).collect())
    }

    fn watch(&self) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel(WATCH_CAPACITY);
        // On failure the channel closes and the engine falls back to its 5 s rescan.
        match adapters::watch(tx) {
            Ok(guard) => *lock(&self.watch) = Some(guard),
            Err(e) => tracing::warn!(error = %e, "adapter change notifications unavailable"),
        }
        rx
    }

    fn bind(&self, socket: &Socket, channel: &ChannelId, family: IpFamily) -> io::Result<()> {
        let entry = self
            .entry(channel)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let index = match family {
            IpFamily::Ipv4 => entry.v4_index,
            IpFamily::Ipv6 => entry.v6_index,
        };
        winnet::bind::bind_to(socket, index, family, None)
    }

    fn listen(&self, channel: &ChannelId, addr: SocketAddrV4) -> io::Result<TcpListener> {
        let entry = self
            .entry(channel)
            .filter(|e| e.listen_ip == Some(*addr.ip()))
            .ok_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))?;
        winnet::bind::listen_on(entry.v4_index, addr)
    }

    fn counters(&self, channel: &ChannelId) -> Option<Counters> {
        let entry = self.entry(channel)?;
        let (rx_bytes, tx_bytes) = winnet::counters::bytes(entry.luid).ok()?;
        Some(Counters { rx_bytes, tx_bytes })
    }

    fn default_channel(&self) -> Option<ChannelId> {
        lock(&self.cache).default.clone()
    }

    fn metered(&self, channel: &ChannelId) -> bool {
        winnet::metered::is_metered(channel)
    }

    fn mark_sparse(&self, file: &File) -> io::Result<()> {
        winnet::file::set_sparse(file)
    }

    fn file_id(&self, file: &File) -> io::Result<FileId> {
        let (volume, index) = winnet::file::identity(file)?;
        Ok(FileId { volume, index })
    }
}
