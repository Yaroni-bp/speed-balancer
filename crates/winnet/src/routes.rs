//! The four capture routes and the IPv6 ULA on the product TUN, via IP Helper
//! (`CreateIpForwardEntry2`, `CreateUnicastIpAddressEntry`), never netsh.
//! Everything here blocks on FFI (and `wait_address_ready` sleeps): call via `spawn_blocking`.
//! [`Ipv6Watch`] reports IPv6 appearing while a session runs with IPv6 capture skipped.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{io, thread};

use sb_core::netplan::{CapturePrefix, IpFamily, LiveRoute, TUN_ULA, TUN_ULA_PREFIX, ipv6};
use tokio::sync::Notify;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, ERROR_OBJECT_ALREADY_EXISTS, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceLuidToIndex, CreateIpForwardEntry2, CreateUnicastIpAddressEntry,
    DeleteIpForwardEntry2, DeleteUnicastIpAddressEntry, GetUnicastIpAddressEntry,
    InitializeIpForwardEntry, InitializeUnicastIpAddressEntry, MIB_IPFORWARD_ROW2,
    MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, NotifyIpInterfaceChange,
    NotifyUnicastIpAddressChange,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, IpDadStatePreferred,
    MIB_IPPROTO_NETMGMT, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET,
};

use crate::adapters::tun_luid;
use crate::mib::{self, MibWatch};
use crate::win::win_err;

const ADDRESS_POLL: Duration = Duration::from_millis(100);

/// Adds `prefix` on-link on the TUN (no gateway). An existing identical route counts as success.
pub fn add_capture(tun: u64, prefix: CapturePrefix) -> io::Result<()> {
    let row = capture_row(tun, prefix);
    // SAFETY: `row` is a fully initialized MIB_IPFORWARD_ROW2.
    match unsafe { CreateIpForwardEntry2(&row) } {
        NO_ERROR | ERROR_OBJECT_ALREADY_EXISTS => Ok(()),
        code => Err(win_err(code)),
    }
}

/// Deletes `prefix` from `tun` only if `tun` is the LUID of the adapter with the product GUID now
/// (SECURITY.md T012); otherwise nothing is touched. A route that is already gone counts as success.
pub fn delete_capture(tun: u64, prefix: CapturePrefix) -> io::Result<()> {
    ensure_product_tun(tun)?;
    let row = capture_row(tun, prefix);
    // SAFETY: `row` is a fully initialized MIB_IPFORWARD_ROW2.
    match unsafe { DeleteIpForwardEntry2(&row) } {
        NO_ERROR | ERROR_NOT_FOUND => Ok(()),
        code => Err(win_err(code)),
    }
}

/// Assigns [`TUN_ULA`]/128 to the TUN, preferred at once (nothing else can own it, so duplicate
/// address detection is skipped). An existing identical address counts as success.
pub fn add_tun_ula(tun: u64) -> io::Result<()> {
    let mut row = ula_row(tun);
    row.OnLinkPrefixLength = TUN_ULA_PREFIX;
    row.DadState = IpDadStatePreferred;
    // SAFETY: `row` is a fully initialized MIB_UNICASTIPADDRESS_ROW.
    match unsafe { CreateUnicastIpAddressEntry(&row) } {
        NO_ERROR | ERROR_OBJECT_ALREADY_EXISTS => Ok(()),
        code => Err(win_err(code)),
    }
}

/// Removes [`TUN_ULA`] from `tun` only if `tun` is the product-GUID adapter now; already gone
/// counts as success.
pub fn remove_tun_ula(tun: u64) -> io::Result<()> {
    ensure_product_tun(tun)?;
    let row = ula_row(tun);
    // SAFETY: LUID and address identify the row to delete.
    match unsafe { DeleteUnicastIpAddressEntry(&row) } {
        NO_ERROR | ERROR_NOT_FOUND | ERROR_FILE_NOT_FOUND => Ok(()),
        code => Err(win_err(code)),
    }
}

/// True when [`TUN_ULA`] is assigned to `luid`.
pub fn has_tun_ula(luid: u64) -> io::Result<bool> {
    // Without an IPv6 interface (capture skipped) the address lookup may fail instead of "not found".
    if !tun_has_ipv6(luid)? {
        return Ok(false);
    }
    Ok(address_state(luid, IpAddr::V6(TUN_ULA))?.is_some())
}

/// False only when the TUN has no IPv6 interface (IPv6 off on the host or unbound from the
/// adapter); any other error is returned, so callers stay fail-closed.
pub fn tun_has_ipv6(tun: u64) -> io::Result<bool> {
    let missing = [ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND].map(|c| Some(c as i32));
    match mib::ip_interface(tun, IpFamily::Ipv6) {
        Ok(_) => Ok(true),
        Err(e) if missing.contains(&e.raw_os_error()) => Ok(false),
        Err(e) => Err(e),
    }
}

/// True when an adapter other than `tun` has IPv6 (`sb_core::netplan::ipv6::host_has_ipv6`).
/// On an error the caller must decide with `host_has_ipv6(tun, None)` (fail-closed).
pub fn host_has_ipv6(tun: u64) -> io::Result<bool> {
    let routes: Vec<LiveRoute> = mib::ipv6_routes()?
        .into_iter()
        .map(|r| LiveRoute {
            dest: IpAddr::V6(r.dest),
            prefix_len: r.prefix_len,
            luid: r.luid,
        })
        .collect();
    let host = ipv6::HostIpv6 {
        routes: &routes,
        addrs: &mib::ipv6_addresses()?,
        interfaces: &mib::ipv6_interfaces()?,
    };
    Ok(ipv6::host_has_ipv6(tun, Some(host)))
}

/// Wakes `on_change` on every IPv6 interface or address change (`NotifyIpInterfaceChange`,
/// `NotifyUnicastIpAddressChange`) until dropped. The callbacks only signal; work happens elsewhere.
pub struct Ipv6Watch {
    // Held only for its Drop (cancel both registrations, then free the context).
    _registrations: MibWatch<Arc<Notify>>,
}

impl Ipv6Watch {
    pub fn start(on_change: Arc<Notify>) -> io::Result<Self> {
        let mut watch = MibWatch::new(on_change);
        // SAFETY: `signal` reads the context as the `Arc<Notify>`, which `watch` keeps alive until
        // the registration is cancelled.
        watch.add(|ctx, handle| unsafe {
            NotifyIpInterfaceChange(
                AF_INET6,
                Some(signal::<MIB_IPINTERFACE_ROW>),
                ctx,
                false,
                handle,
            )
        })?;
        // SAFETY: as above.
        watch.add(|ctx, handle| unsafe {
            NotifyUnicastIpAddressChange(
                AF_INET6,
                Some(signal::<MIB_UNICASTIPADDRESS_ROW>),
                ctx,
                false,
                handle,
            )
        })?;
        Ok(Self {
            _registrations: watch,
        })
    }
}

/// Change callback for any row type: wake the waiting session.
unsafe extern "system" fn signal<R>(
    ctx: *const c_void,
    _row: *const R,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: `ctx` is the `Arc<Notify>` the watch keeps alive until every registration is cancelled.
    unsafe { (*ctx.cast::<Arc<Notify>>()).notify_one() };
}

/// LUID of the product-GUID adapter if its interface index is `if_index` (the adapter a TUN
/// library just opened), else `None`.
pub fn product_tun_with_index(if_index: u32) -> io::Result<Option<u64>> {
    let Some(luid) = tun_luid()? else {
        return Ok(None);
    };
    let row_luid = NET_LUID_LH { Value: luid };
    let mut index = 0u32;
    // SAFETY: both pointers are valid locals for the duration of the call.
    let rc = unsafe { ConvertInterfaceLuidToIndex(&row_luid, &mut index) };
    if rc != NO_ERROR {
        return Err(win_err(rc));
    }
    Ok((index == if_index).then_some(luid))
}

fn ensure_product_tun(luid: u64) -> io::Result<()> {
    if tun_luid()? != Some(luid) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "LUID is not the product TUN",
        ));
    }
    Ok(())
}

fn capture_row(tun: u64, prefix: CapturePrefix) -> MIB_IPFORWARD_ROW2 {
    let mut row = MIB_IPFORWARD_ROW2::default();
    // SAFETY: `row` is a valid, writable MIB_IPFORWARD_ROW2.
    unsafe { InitializeIpForwardEntry(&mut row) };
    let dest = prefix.dest();
    let on_link = match dest {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    row.InterfaceLuid.Value = tun;
    row.DestinationPrefix.Prefix = sockaddr(dest);
    row.DestinationPrefix.PrefixLength = CapturePrefix::LEN;
    row.NextHop = sockaddr(on_link);
    row.Metric = 0;
    row.Protocol = MIB_IPPROTO_NETMGMT;
    row
}

fn ula_row(tun: u64) -> MIB_UNICASTIPADDRESS_ROW {
    address_row(tun, IpAddr::V6(TUN_ULA))
}

fn address_row(luid: u64, addr: IpAddr) -> MIB_UNICASTIPADDRESS_ROW {
    let mut row = MIB_UNICASTIPADDRESS_ROW::default();
    // SAFETY: `row` is a valid, writable MIB_UNICASTIPADDRESS_ROW.
    unsafe { InitializeUnicastIpAddressEntry(&mut row) };
    row.InterfaceLuid.Value = luid;
    row.Address = sockaddr(addr);
    row
}

fn sockaddr(addr: IpAddr) -> SOCKADDR_INET {
    match addr {
        IpAddr::V4(v4) => SOCKADDR_INET {
            Ipv4: SOCKADDR_IN {
                sin_family: AF_INET,
                sin_addr: IN_ADDR {
                    // S_addr holds the address bytes in network order.
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(v4.octets()),
                    },
                },
                ..Default::default()
            },
        },
        IpAddr::V6(v6) => SOCKADDR_INET {
            Ipv6: SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 { Byte: v6.octets() },
                },
                ..Default::default()
            },
        },
    }
}

/// Waits until `addr` on `luid` has passed duplicate address detection, so programs can use it as
/// a source before the capture routes send their traffic to the TUN.
pub fn wait_address_ready(luid: u64, addr: IpAddr, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if address_state(luid, addr)? == Some(IpDadStatePreferred) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        thread::sleep(ADDRESS_POLL);
    }
}

fn address_state(luid: u64, addr: IpAddr) -> io::Result<Option<i32>> {
    let mut row = address_row(luid, addr);
    // SAFETY: LUID and address identify the row to read; the OS fills the rest.
    match unsafe { GetUnicastIpAddressEntry(&mut row) } {
        NO_ERROR => Ok(Some(row.DadState)),
        ERROR_NOT_FOUND | ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(win_err(code)),
    }
}
