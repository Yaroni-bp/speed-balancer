//! Adapter enumeration (`GetAdaptersAddresses`) and change notifications (FR-001).
//! `list`, `tun_luid` and `default_route_luid` block on FFI: call them via `spawn_blocking`.

use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::time::Duration;

use sb_core::api::{ChannelId, ChannelType};
use sb_core::channel::{AdapterInfo, classify, is_vpn};
use sb_core::ids::parse_guid;
use sb_core::netplan::{IpFamily, is_tun_guid};
use tokio::sync::mpsc::Sender;
use tokio::sync::mpsc::error::TrySendError;
use tokio::task::JoinHandle;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH, MIB_IPINTERFACE_ROW,
    MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};

use crate::mib::{self, MibWatch};
use crate::win::{format_guid, from_wide_ptr, win_err};

/// IANA ifTypes of real network hardware: Ethernet variants, Wi-Fi, mobile broadband (net-merge).
const PHYSICAL_IF_TYPES: [u32; 7] = [6, 62, 69, 117, 71, 243, 244];
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const GAA_FLAGS: u32 = GAA_FLAG_INCLUDE_GATEWAYS
    | GAA_FLAG_SKIP_ANYCAST
    | GAA_FLAG_SKIP_MULTICAST
    | GAA_FLAG_SKIP_DNS_SERVER;
const GAA_INITIAL_BYTES: u32 = 32 * 1024;
const GAA_TRIES: usize = 4;
/// Fallback rescan tick; NotifyIpInterfaceChange misses address-only changes (FR-001: ≤ 5 s).
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// One adapter that is up (loopback and the product's own TUN are never listed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// Adapter GUID in the `ChannelId` format (lowercase, braces).
    pub guid: ChannelId,
    pub luid: u64,
    /// IPv4 interface index (0 when IPv4 is off on the adapter).
    pub if_index: u32,
    /// IPv6 interface index (0 when IPv6 is off on the adapter).
    pub ipv6_if_index: u32,
    pub info: AdapterInfo,
    /// Channel type; `None` for VPN, virtual and non-hardware ifTypes.
    pub kind: Option<ChannelType>,
    /// VPN adapter (feeds the System-wide VPN warning).
    pub vpn: bool,
    pub ipv4: Option<Ipv4Addr>,
    pub ipv6: Option<Ipv6Addr>,
    pub gateway_v4: bool,
    pub gateway_v6: bool,
}

impl Adapter {
    /// A channel: physical hardware with a default gateway (FR-001).
    pub fn is_channel(&self) -> bool {
        self.kind.is_some() && (self.gateway_v4 || self.gateway_v6)
    }

    /// Interface index for `family`, as `bind::bind_to` expects it.
    pub fn index_for(&self, family: IpFamily) -> u32 {
        match family {
            IpFamily::Ipv4 => self.if_index,
            IpFamily::Ipv6 => self.ipv6_if_index,
        }
    }
}

/// Up adapters except loopback and the product TUN; filter with [`Adapter::is_channel`].
/// Blocks: call via `spawn_blocking`.
pub fn list() -> io::Result<Vec<Adapter>> {
    let all = walk(|a| {
        let up = a.OperStatus == IfOperStatusUp && a.IfType != IF_TYPE_SOFTWARE_LOOPBACK;
        up.then(|| to_adapter(a)).flatten()
    })?;
    Ok(all.into_iter().filter(|a| !is_tun_guid(&a.guid)).collect())
}

/// LUID of the product's Wintun adapter if it is present (up or down).
/// Blocks: call via `spawn_blocking`.
pub fn tun_luid() -> io::Result<Option<u64>> {
    let found = walk(|a| {
        let guid = adapter_guid(a)?;
        // SAFETY: NET_LUID_LH is a plain 64-bit union; `Value` covers all of it.
        let luid = unsafe { a.Luid.Value };
        is_tun_guid(&guid).then_some(luid)
    })?;
    Ok(found.first().copied())
}

/// LUID of the adapter Windows sends ordinary traffic through: the `0.0.0.0/0` route with the
/// lowest route + interface metric. The TUN's `/1` capture routes never count.
/// Blocks: call via `spawn_blocking`.
pub fn default_route_luid() -> io::Result<Option<u64>> {
    let tun = tun_luid()?;
    let best = mib::ipv4_routes()?
        .into_iter()
        .filter(|r| r.prefix_len == 0 && Some(r.luid) != tun)
        .filter_map(|r| {
            let if_metric = mib::ip_interface(r.luid, IpFamily::Ipv4).ok()?.Metric;
            Some((r.metric.saturating_add(if_metric), r.luid))
        })
        .min_by_key(|(metric, _)| *metric);
    Ok(best.map(|(_, luid)| luid))
}

/// Calls `pick` for every adapter `GetAdaptersAddresses` reports and keeps the `Some` results.
fn walk<T>(mut pick: impl FnMut(&IP_ADAPTER_ADDRESSES_LH) -> Option<T>) -> io::Result<Vec<T>> {
    let mut size = GAA_INITIAL_BYTES;
    for _ in 0..GAA_TRIES {
        // u64 elements keep the buffer 8-aligned for IP_ADAPTER_ADDRESSES_LH.
        let mut buf = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
        let head = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `buf` is aligned and at least `size` bytes; the OS writes a linked list inside it.
        let rc = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC),
                GAA_FLAGS,
                ptr::null(),
                head,
                &mut size,
            )
        };
        match rc {
            NO_ERROR => return Ok(collect(head, &mut pick)),
            ERROR_NO_DATA => return Ok(Vec::new()),
            ERROR_BUFFER_OVERFLOW => continue,
            code => return Err(win_err(code)),
        }
    }
    Err(win_err(ERROR_BUFFER_OVERFLOW))
}

fn collect<T>(
    head: *const IP_ADAPTER_ADDRESSES_LH,
    pick: &mut impl FnMut(&IP_ADAPTER_ADDRESSES_LH) -> Option<T>,
) -> Vec<T> {
    let mut out = Vec::new();
    let mut cur = head;
    // SAFETY: every node is null or points into the caller's live buffer filled by the OS.
    while let Some(node) = unsafe { cur.as_ref() } {
        out.extend(pick(node));
        cur = node.Next;
    }
    out
}

fn adapter_guid(a: &IP_ADAPTER_ADDRESSES_LH) -> Option<String> {
    if a.AdapterName.is_null() {
        return None;
    }
    // SAFETY: AdapterName is a NUL-terminated ANSI string inside the GAA buffer.
    let name = unsafe { std::ffi::CStr::from_ptr(a.AdapterName.cast()) };
    parse_guid(name.to_str().ok()?).map(format_guid)
}

fn to_adapter(a: &IP_ADAPTER_ADDRESSES_LH) -> Option<Adapter> {
    let info = AdapterInfo {
        if_type: a.IfType,
        description: from_wide_ptr(a.Description),
        friendly_name: from_wide_ptr(a.FriendlyName),
    };
    let (gateway_v4, gateway_v6) = gateway_families(a);
    // SAFETY: plain-data unions filled by the OS; both views cover the whole value.
    let (luid, if_index) = unsafe { (a.Luid.Value, a.Anonymous1.Anonymous.IfIndex) };
    Some(Adapter {
        guid: adapter_guid(a)?,
        luid,
        if_index,
        ipv6_if_index: a.Ipv6IfIndex,
        kind: channel_kind(&info),
        vpn: is_vpn(&info),
        ipv4: unicast(a).find_map(|ip| match ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        }),
        ipv6: unicast(a).find_map(|ip| match ip {
            IpAddr::V6(v6) if !v6.is_unicast_link_local() => Some(v6),
            _ => None,
        }),
        info,
        gateway_v4,
        gateway_v6,
    })
}

fn channel_kind(info: &AdapterInfo) -> Option<ChannelType> {
    PHYSICAL_IF_TYPES
        .contains(&info.if_type)
        .then(|| classify(info))
        .flatten()
}

fn gateway_families(a: &IP_ADAPTER_ADDRESSES_LH) -> (bool, bool) {
    let mut found = (false, false);
    let mut cur = a.FirstGatewayAddress;
    // SAFETY: the gateway list lives in the same GAA buffer as `a`.
    while let Some(gw) = unsafe { cur.as_ref() } {
        match socket_ip(&gw.Address) {
            Some(IpAddr::V4(_)) => found.0 = true,
            Some(IpAddr::V6(_)) => found.1 = true,
            None => {}
        }
        cur = gw.Next;
    }
    found
}

fn unicast(a: &IP_ADAPTER_ADDRESSES_LH) -> impl Iterator<Item = IpAddr> + '_ {
    let mut cur = a.FirstUnicastAddress;
    std::iter::from_fn(move || {
        // SAFETY: the unicast list lives in the same GAA buffer as `a`.
        let node = unsafe { cur.as_ref() }?;
        cur = node.Next;
        Some(socket_ip(&node.Address))
    })
    .flatten()
}

fn socket_ip(addr: &SOCKET_ADDRESS) -> Option<IpAddr> {
    let sa: *const SOCKADDR = addr.lpSockaddr;
    // SAFETY: lpSockaddr is null or a sockaddr of the family it declares, inside the GAA buffer.
    unsafe {
        match sa.as_ref()?.sa_family {
            AF_INET => {
                let v4 = &*sa.cast::<SOCKADDR_IN>();
                Some(IpAddr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes()))
            }
            AF_INET6 => {
                let v6 = &*sa.cast::<SOCKADDR_IN6>();
                Some(IpAddr::from(v6.sin6_addr.u.Byte))
            }
            _ => None,
        }
    }
}

/// Live change subscription; dropping it stops the poll and unregisters the OS callback.
pub struct WatchGuard {
    // Held only for its Drop (cancel, then free the Sender).
    _notify: MibWatch<Sender<()>>,
    poll: JoinHandle<()>,
}

/// Sends `()` on every IP interface change and every [`POLL_INTERVAL`]; the receiver then rescans.
/// Must be called inside a tokio runtime (it spawns the poll task); it does not block.
pub fn watch(tx: Sender<()>) -> io::Result<WatchGuard> {
    let poll_tx = tx.clone();
    let mut notify = MibWatch::new(tx);
    // SAFETY: `on_change` reads the context as the Sender; `notify` keeps it alive until the
    // registration is cancelled.
    notify.add(|ctx, handle| unsafe {
        NotifyIpInterfaceChange(AF_UNSPEC, Some(on_change), ctx, false, handle)
    })?;
    let poll = tokio::spawn(poll_loop(poll_tx));
    Ok(WatchGuard {
        _notify: notify,
        poll,
    })
}

unsafe extern "system" fn on_change(
    ctx: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: `ctx` is the Sender boxed by the guard's MibWatch, alive until it is cancelled.
    let tx = unsafe { &*ctx.cast::<Sender<()>>() };
    // A full channel already holds a pending rescan; a closed one is cleaned up by the guard.
    let _ = tx.try_send(());
}

async fn poll_loop(tx: Sender<()>) {
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        if let Err(TrySendError::Closed(())) = tx.try_send(()) {
            return;
        }
    }
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        // `_notify` drops after this: cancel, then the Sender is freed.
        self.poll.abort();
    }
}
