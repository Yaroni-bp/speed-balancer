//! `weakHostSend` / `forwarding` writes on channel adapters (SECURITY.md T012): only ever off, except
//! a restore turning `weakHostSend` back on; `weakHostReceive` is never touched. Blocking FFI.

use std::io;

use sb_core::netplan::{IfSetting, IpFamily};
use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{MIB_IPINTERFACE_ROW, SetIpInterfaceEntry};

use crate::mib;
use crate::win::win_err;

/// The two flags as they are now.
pub fn current(luid: u64, family: IpFamily) -> io::Result<IfSetting> {
    mib::if_flags(luid, family)
}

/// Turns both flags off (else Windows ignores IP_UNICAST_IF and pinned flows loop into the TUN).
/// Call only for adapters already validated as channels.
pub fn turn_off(luid: u64, family: IpFamily) -> io::Result<()> {
    update(luid, family, |row| {
        row.WeakHostSend = false;
        row.ForwardingEnabled = false;
    })
}

/// Restore: turns `weakHostSend` back on and nothing else.
pub fn restore_weak_host_send(luid: u64, family: IpFamily) -> io::Result<()> {
    update(luid, family, |row| row.WeakHostSend = true)
}

fn update(
    luid: u64,
    family: IpFamily,
    change: impl FnOnce(&mut MIB_IPINTERFACE_ROW),
) -> io::Result<()> {
    let mut row = mib::ip_interface(luid, family)?;
    change(&mut row);
    if family == IpFamily::Ipv4 {
        // GetIpInterfaceEntry may report a SitePrefixLength that SetIpInterfaceEntry rejects for IPv4.
        row.SitePrefixLength = 0;
    }
    // SAFETY: `row` was read by GetIpInterfaceEntry for this LUID and family; only flags changed.
    match unsafe { SetIpInterfaceEntry(&mut row) } {
        NO_ERROR => Ok(()),
        code => Err(win_err(code)),
    }
}
