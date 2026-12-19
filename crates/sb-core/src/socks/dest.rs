//! Destination rule (R4): applied to the final, parsed IP — after DNS for domain requests.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use super::SocksReply;

/// Rejects port 0, loopback, unspecified (incl. 0.0.0.0/8), link-local and multicast, also in
/// IPv4-mapped / IPv4-compatible IPv6 form. Private LAN ranges stay allowed (LAN peers).
pub fn check_destination(addr: SocketAddr) -> Result<(), SocksReply> {
    if addr.port() == 0 || is_blocked(addr.ip()) {
        return Err(SocksReply::NotAllowed);
    }
    Ok(())
}

fn is_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unicast_link_local()
                // `to_ipv4` covers both `::ffff:a.b.c.d` and `::a.b.c.d`.
                || v6.to_ipv4().is_some_and(is_blocked_v4)
        }
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 0 || ip.is_loopback() || ip.is_link_local() || ip.is_multicast()
}
