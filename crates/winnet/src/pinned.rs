//! Outbound IPv4 sockets pinned to one channel for the helper's relay (`bind::bind_to` inside).
//! Async and non-blocking: use directly on the tokio runtime.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use sb_core::netplan::IpFamily;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::{TcpSocket, TcpStream, UdpSocket};

use crate::bind::bind_to;

/// Where a relayed flow leaves: the channel's IPv4 interface index and, if known, its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Egress {
    pub if_index: u32,
    pub source: Option<Ipv4Addr>,
}

fn pinned(kind: Type, protocol: Protocol, egress: Egress) -> io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, kind, Some(protocol))?;
    bind_to(
        &socket,
        egress.if_index,
        IpFamily::Ipv4,
        egress.source.map(IpAddr::V4),
    )?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// TCP connection to `remote` that leaves through `egress`, or `TimedOut` after `timeout`.
pub async fn tcp_connect(
    remote: SocketAddrV4,
    egress: Egress,
    timeout: Duration,
) -> io::Result<TcpStream> {
    let socket = pinned(Type::STREAM, Protocol::TCP, egress)?;
    let socket = TcpSocket::from_std_stream(socket.into());
    let stream = tokio::time::timeout(timeout, socket.connect(remote.into()))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// UDP socket connected to `remote` that leaves through `egress`.
pub fn udp_connect(remote: SocketAddrV4, egress: Egress) -> io::Result<UdpSocket> {
    let socket = pinned(Type::DGRAM, Protocol::UDP, egress)?;
    socket.connect(&remote.into())?;
    UdpSocket::from_std(socket.into())
}
