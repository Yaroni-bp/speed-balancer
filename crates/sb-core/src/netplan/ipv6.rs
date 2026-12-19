//! Whether a session captures IPv6 (D27) or may skip it: skipping is allowed only when IPv6 is off on
//! the TUN and on every other adapter, so no IPv6 can leak. A skip is re-checked for the whole session.

use std::net::{IpAddr, Ipv6Addr};

use super::LiveRoute;

/// IANA ifType of the software loopback; a NET_LUID keeps the ifType in its top 16 bits.
const IF_TYPE_SOFTWARE_LOOPBACK: u64 = 24;
const LUID_IF_TYPE_SHIFT: u32 = 48;

/// How adding the TUN ULA went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UlaOutcome {
    Added,
    /// The TUN has no IPv6 interface (IPv6 disabled on the host or unbound from the adapter).
    Ipv6Unavailable,
    /// Any other failure.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ipv6Plan {
    /// Add the IPv6 reject routes.
    Capture,
    /// No IPv6 anywhere: run the session without IPv6 capture (re-checked while it runs).
    Skip,
    /// Fail the start or end the session (`apply_failed`).
    Fail,
}

/// One IPv6 address assigned on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostAddr {
    pub addr: Ipv6Addr,
    pub luid: u64,
}

/// The host's IPv6 tables as read now.
#[derive(Debug, Clone, Copy)]
pub struct HostIpv6<'a> {
    pub routes: &'a [LiveRoute],
    pub addrs: &'a [HostAddr],
    /// LUIDs that have an IPv6 interface.
    pub interfaces: &'a [u64],
}

pub fn ipv6_plan(ula: UlaOutcome, host_has_ipv6: bool) -> Ipv6Plan {
    match ula {
        UlaOutcome::Added => Ipv6Plan::Capture,
        UlaOutcome::Ipv6Unavailable if !host_has_ipv6 => Ipv6Plan::Skip,
        UlaOutcome::Ipv6Unavailable | UlaOutcome::Failed => Ipv6Plan::Fail,
    }
}

/// True when an adapter other than the TUN and loopback has IPv6 at all: an IPv6 interface, any
/// address (link-local proves IPv6 is bound and SLAAC may follow) or a default route. `None` (a
/// table could not be read) counts as yes, so the skip stays fail-closed.
pub fn host_has_ipv6(tun: u64, host: Option<HostIpv6<'_>>) -> bool {
    let Some(host) = host else {
        return true;
    };
    let other = |luid: u64| luid != tun && !is_loopback(luid);
    let default_route = host.routes.iter().any(|r| {
        other(r.luid) && r.prefix_len == 0 && matches!(r.dest, IpAddr::V6(d) if d.is_unspecified())
    });
    default_route
        || host.interfaces.iter().any(|&luid| other(luid))
        || host.addrs.iter().any(|a| other(a.luid) && assigned(a.addr))
}

/// While capture is skipped, whether a re-check (on `update` or a change notification) must start
/// it now. `tun_has_ipv6` is `None` when the TUN could not be read, which counts as yes.
pub fn capture_required(skipped: bool, tun_has_ipv6: Option<bool>, host_has_ipv6: bool) -> bool {
    skipped && (tun_has_ipv6 != Some(false) || host_has_ipv6)
}

fn is_loopback(luid: u64) -> bool {
    luid >> LUID_IF_TYPE_SHIFT == IF_TYPE_SOFTWARE_LOOPBACK
}

fn assigned(addr: Ipv6Addr) -> bool {
    !(addr.is_unspecified() || addr.is_loopback() || addr.is_multicast())
}
