//! Pins a socket to one channel (FR-006): IP_UNICAST_IF / IPV6_UNICAST_IF, optionally a source IP.
//! Call before `connect`. Non-blocking (a setsockopt and a bind), safe to call on the runtime.

use std::io;
use std::net::{IpAddr, SocketAddr, SocketAddrV4, TcpListener};
use std::os::windows::io::AsRawSocket;

use sb_core::netplan::IpFamily;
use socket2::{Domain, Protocol, Socket, Type};
use windows_sys::Win32::Networking::WinSock::{
    IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, SO_EXCLUSIVEADDRUSE, SOCKET,
    SOCKET_ERROR, SOL_SOCKET, setsockopt,
};

const LISTEN_BACKLOG: i32 = 128;
const ENABLED: u32 = 1;

/// Forces the egress interface of `socket` to `if_index` (the adapter's index for `family`, see
/// `Adapter::index_for`) and, with `source`, binds that local address (port 0).
/// Index 0 is refused: it would silently clear the pin and leak traffic to the default route.
pub fn bind_to(
    socket: &Socket,
    if_index: u32,
    family: IpFamily,
    source: Option<IpAddr>,
) -> io::Result<()> {
    if if_index == 0 || source.is_some_and(|ip| ip_family(ip) != family) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    set_unicast_if(socket, if_index, family)?;
    if let Some(ip) = source {
        socket.bind(&SocketAddr::new(ip, 0).into())?;
    }
    Ok(())
}

/// Listener on one adapter address, pinned to that adapter. No other program can share the port
/// (SO_EXCLUSIVEADDRUSE); the unspecified address and loopback are refused.
pub fn listen_on(if_index: u32, addr: SocketAddrV4) -> io::Result<TcpListener> {
    let ip = addr.ip();
    if if_index == 0 || ip.is_unspecified() || ip.is_loopback() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    set_option(&socket, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, ENABLED)?;
    set_unicast_if(&socket, if_index, IpFamily::Ipv4)?;
    socket.bind(&addr.into())?;
    socket.listen(LISTEN_BACKLOG)?;
    Ok(socket.into())
}

fn ip_family(ip: IpAddr) -> IpFamily {
    match ip {
        IpAddr::V4(_) => IpFamily::Ipv4,
        IpAddr::V6(_) => IpFamily::Ipv6,
    }
}

fn set_unicast_if(socket: &Socket, if_index: u32, family: IpFamily) -> io::Result<()> {
    // IPv4 takes the index in network byte order (htonl), IPv6 in host order (STACK.md note 6).
    let (level, name, value) = match family {
        IpFamily::Ipv4 => (IPPROTO_IP, IP_UNICAST_IF, if_index.to_be()),
        IpFamily::Ipv6 => (IPPROTO_IPV6, IPV6_UNICAST_IF, if_index),
    };
    set_option(socket, level, name, value)
}

fn set_option(socket: &Socket, level: i32, name: i32, value: u32) -> io::Result<()> {
    let raw = SOCKET::try_from(socket.as_raw_socket())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `raw` is the live socket owned by `socket`; optval points to a 4-byte DWORD.
    let rc = unsafe {
        setsockopt(
            raw,
            level,
            name,
            (&raw const value).cast(),
            size_of::<u32>() as i32,
        )
    };
    if rc == SOCKET_ERROR {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
