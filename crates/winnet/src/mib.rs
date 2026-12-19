//! Read-only IP Helper tables shared by the modules: routes, IPv6 addresses, per-interface IP
//! settings; and the change-notification registrations ([`MibWatch`]).

use std::ffi::c_void;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr;

use sb_core::netplan::ipv6::HostAddr;
use sb_core::netplan::{IfSetting, IpFamily};
use windows_sys::Win32::Foundation::{HANDLE, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, FreeMibTable, GetIpForwardTable2, GetIpInterfaceEntry,
    GetIpInterfaceTable, GetUnicastIpAddressTable, InitializeIpInterfaceEntry, MIB_IPFORWARD_ROW2,
    MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW, MIB_IPINTERFACE_TABLE, MIB_UNICASTIPADDRESS_ROW,
    MIB_UNICASTIPADDRESS_TABLE,
};
use windows_sys::Win32::Networking::WinSock::{ADDRESS_FAMILY, AF_INET, AF_INET6};

use crate::win::win_err;

/// One IPv4 route as the system has it now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Route4 {
    pub dest: Ipv4Addr,
    pub prefix_len: u8,
    pub luid: u64,
    pub metric: u32,
}

pub(crate) fn family(family: IpFamily) -> ADDRESS_FAMILY {
    match family {
        IpFamily::Ipv4 => AF_INET,
        IpFamily::Ipv6 => AF_INET6,
    }
}

/// Frees a table returned by an IP Helper `Get*Table2` call.
struct MibTable<T>(*mut T);

impl<T> Drop for MibTable<T> {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a `Get*Table2` call and is freed exactly once.
        unsafe { FreeMibTable(self.0.cast()) };
    }
}

/// An IP Helper `*_TABLE2`: `NumEntries` rows laid out after the header.
trait MibRows {
    type Row;
    fn first_and_count(&self) -> (*const Self::Row, u32);
}

macro_rules! mib_rows {
    ($($table:ty => $row:ty),* $(,)?) => {$(
        impl MibRows for $table {
            type Row = $row;
            fn first_and_count(&self) -> (*const $row, u32) {
                (self.Table.as_ptr(), self.NumEntries)
            }
        }
    )*};
}

mib_rows!(
    MIB_UNICASTIPADDRESS_TABLE => MIB_UNICASTIPADDRESS_ROW,
    MIB_IPINTERFACE_TABLE => MIB_IPINTERFACE_ROW,
    MIB_IPFORWARD_TABLE2 => MIB_IPFORWARD_ROW2,
);

/// Runs one `Get*Table2` call (`get` fills the table pointer and returns its status), maps every
/// row and frees the table.
fn read_table<T: MibRows, U>(
    get: impl FnOnce(&mut *mut T) -> u32,
    map: impl FnMut(&T::Row) -> U,
) -> io::Result<Vec<U>> {
    let mut table: *mut T = ptr::null_mut();
    let rc = get(&mut table);
    if rc != NO_ERROR {
        return Err(win_err(rc));
    }
    let guard = MibTable(table);
    // SAFETY: the table holds `NumEntries` rows laid out after the header, alive until `guard` drops.
    let rows = unsafe {
        let (first, count) = (*guard.0).first_and_count();
        std::slice::from_raw_parts(first, count as usize)
    };
    Ok(rows.iter().map(map).collect())
}

/// Every IPv6 unicast address with its interface (`GetUnicastIpAddressTable`).
pub(crate) fn ipv6_addresses() -> io::Result<Vec<HostAddr>> {
    read_table(
        // SAFETY: the pointer receives an OS-allocated table, freed by `read_table`.
        |table| unsafe { GetUnicastIpAddressTable(AF_INET6, table) },
        address_from_row,
    )
}

/// LUID of every interface that has an IPv6 interface (`GetIpInterfaceTable`).
pub(crate) fn ipv6_interfaces() -> io::Result<Vec<u64>> {
    read_table(
        // SAFETY: the pointer receives an OS-allocated table, freed by `read_table`.
        |table| unsafe { GetIpInterfaceTable(AF_INET6, table) },
        // SAFETY: the LUID union is plain data; reading it as a u64 is always valid.
        |r: &MIB_IPINTERFACE_ROW| unsafe { r.InterfaceLuid.Value },
    )
}

fn address_from_row(row: &MIB_UNICASTIPADDRESS_ROW) -> HostAddr {
    // SAFETY: the table was requested for AF_INET6, so the address is a SOCKADDR_IN6; LUID is plain data.
    let (bytes, luid) = unsafe { (row.Address.Ipv6.sin6_addr.u.Byte, row.InterfaceLuid.Value) };
    HostAddr {
        addr: Ipv6Addr::from(bytes),
        luid,
    }
}

/// One IPv6 route as the system has it now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Route6 {
    pub dest: Ipv6Addr,
    pub prefix_len: u8,
    pub luid: u64,
}

/// Every IPv4 route (`GetIpForwardTable2`).
pub(crate) fn ipv4_routes() -> io::Result<Vec<Route4>> {
    forward_rows(AF_INET, route_from_row)
}

/// Every IPv6 route (`GetIpForwardTable2`).
pub(crate) fn ipv6_routes() -> io::Result<Vec<Route6>> {
    forward_rows(AF_INET6, route6_from_row)
}

fn forward_rows<T>(fam: ADDRESS_FAMILY, map: fn(&MIB_IPFORWARD_ROW2) -> T) -> io::Result<Vec<T>> {
    // SAFETY: the pointer receives an OS-allocated table, freed by `read_table`.
    read_table(|table| unsafe { GetIpForwardTable2(fam, table) }, map)
}

fn route6_from_row(row: &MIB_IPFORWARD_ROW2) -> Route6 {
    // SAFETY: the table was requested for AF_INET6, so the prefix is a SOCKADDR_IN6; LUID is plain data.
    let (bytes, luid) = unsafe {
        (
            row.DestinationPrefix.Prefix.Ipv6.sin6_addr.u.Byte,
            row.InterfaceLuid.Value,
        )
    };
    Route6 {
        dest: Ipv6Addr::from(bytes),
        prefix_len: row.DestinationPrefix.PrefixLength,
        luid,
    }
}

fn route_from_row(row: &MIB_IPFORWARD_ROW2) -> Route4 {
    // SAFETY: the table was requested for AF_INET, so the prefix is a SOCKADDR_IN; LUID is plain data.
    let (addr, luid) = unsafe {
        (
            row.DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr,
            row.InterfaceLuid.Value,
        )
    };
    Route4 {
        // S_addr holds the address bytes in network order.
        dest: Ipv4Addr::from(addr.to_ne_bytes()),
        prefix_len: row.DestinationPrefix.PrefixLength,
        luid,
        metric: row.Metric,
    }
}

/// Current IP settings of one interface for one family (`GetIpInterfaceEntry`).
pub(crate) fn ip_interface(luid: u64, fam: IpFamily) -> io::Result<MIB_IPINTERFACE_ROW> {
    let mut row = MIB_IPINTERFACE_ROW::default();
    // SAFETY: `row` is a valid, writable MIB_IPINTERFACE_ROW.
    unsafe { InitializeIpInterfaceEntry(&mut row) };
    row.Family = family(fam);
    row.InterfaceLuid.Value = luid;
    // SAFETY: family and LUID identify the row to read; the OS fills the rest.
    let rc = unsafe { GetIpInterfaceEntry(&mut row) };
    if rc != NO_ERROR {
        return Err(win_err(rc));
    }
    Ok(row)
}

/// MIB change registrations (`Notify*Change`) sharing one boxed context `C` that their callbacks
/// read as `&C`. Drop cancels each (waiting for a running callback), then frees the context.
pub(crate) struct MibWatch<C> {
    handles: Vec<HANDLE>,
    ctx: *mut C,
}

// SAFETY: the handles are process-wide registrations cancelled once in `drop`; callbacks on OS
// threads only read the context, so `C: Send + Sync` makes the whole value Send.
unsafe impl<C: Send + Sync> Send for MibWatch<C> {}

impl<C> MibWatch<C> {
    pub(crate) fn new(ctx: C) -> Self {
        Self {
            handles: Vec::new(),
            ctx: Box::into_raw(Box::new(ctx)),
        }
    }

    /// One registration: `register` gets the context pointer and the handle slot and returns the
    /// status; its callback must read the context only as `&C`.
    pub(crate) fn add(
        &mut self,
        register: impl FnOnce(*const c_void, &mut HANDLE) -> u32,
    ) -> io::Result<()> {
        let mut handle: HANDLE = ptr::null_mut();
        let rc = register(self.ctx.cast_const().cast(), &mut handle);
        if rc != NO_ERROR {
            return Err(win_err(rc));
        }
        self.handles.push(handle);
        Ok(())
    }
}

impl<C> Drop for MibWatch<C> {
    fn drop(&mut self) {
        for handle in self.handles.drain(..) {
            // SAFETY: a handle from a successful registration, cancelled once; this waits for a
            // running callback, so nothing uses the context after the loop.
            unsafe { CancelMibChangeNotify2(handle) };
        }
        // SAFETY: from `Box::into_raw` in `new`; no callback can run any more; freed once.
        drop(unsafe { Box::from_raw(self.ctx) });
    }
}

/// The two flags the helper may change, as they are now.
pub(crate) fn if_flags(luid: u64, fam: IpFamily) -> io::Result<IfSetting> {
    let row = ip_interface(luid, fam)?;
    Ok(IfSetting {
        luid,
        family: fam,
        weak_host_send: row.WeakHostSend,
        forwarding: row.ForwardingEnabled,
    })
}
