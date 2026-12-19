//! SOCKS5 request parser for the internal proxy (contracts/socks5-internal.md, RFC 1928 + RFC 1929 subset).
//! Every parser takes the bytes read so far: `Ok(None)` = need more, `Err(reply)` = send `reply.bytes()` and close.

mod dest;
#[cfg(test)]
mod tests;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub use dest::check_destination;

const VERSION: u8 = 5;
const AUTH_VERSION: u8 = 1;
const METHOD_USER_PASS: u8 = 0x02;
const CMD_CONNECT: u8 = 1;
const ATYP_V4: u8 = 1;
const ATYP_DOMAIN: u8 = 3;
const ATYP_V6: u8 = 4;
const REQUEST_HEADER: usize = 4;

/// Method selection answer when the client offers user/pass.
pub const METHOD_SELECTED: [u8; 2] = [VERSION, METHOD_USER_PASS];
/// RFC 1929 success status.
pub const AUTH_OK: [u8; 2] = [AUTH_VERSION, 0x00];

/// A refusal and the exact bytes it puts on the wire before closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocksReply {
    GeneralFailure,
    NotAllowed,
    NetworkUnreachable,
    HostUnreachable,
    ConnectionRefused,
    CommandNotSupported,
    AddressTypeNotSupported,
    /// Method negotiation without user/pass: `[5, 0xFF]`.
    NoAcceptableMethods,
    /// RFC 1929 failure status: `[1, 1]`.
    AuthFailed,
    /// Not SOCKS5 at all: close without a reply.
    Close,
}

impl SocksReply {
    pub fn bytes(self) -> Vec<u8> {
        let rep = match self {
            Self::NoAcceptableMethods => return vec![VERSION, 0xFF],
            Self::AuthFailed => return vec![AUTH_VERSION, 0x01],
            Self::Close => return Vec::new(),
            Self::GeneralFailure => 0x01,
            Self::NotAllowed => 0x02,
            Self::NetworkUnreachable => 0x03,
            Self::HostUnreachable => 0x04,
            Self::ConnectionRefused => 0x05,
            Self::CommandNotSupported => 0x07,
            Self::AddressTypeNotSupported => 0x08,
        };
        reply(rep, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
    }
}

/// RFC 1928 success reply carrying the bound address of the outgoing socket.
pub fn success_reply(bound: SocketAddr) -> Vec<u8> {
    reply(0x00, bound)
}

fn reply(rep: u8, bound: SocketAddr) -> Vec<u8> {
    let mut out = vec![VERSION, rep, 0x00];
    match bound.ip() {
        IpAddr::V4(ip) => out.extend([ATYP_V4].into_iter().chain(ip.octets())),
        IpAddr::V6(ip) => out.extend([ATYP_V6].into_iter().chain(ip.octets())),
    }
    out.extend(bound.port().to_be_bytes());
    out
}

/// A complete message and how many bytes of the input it used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed<T> {
    pub value: T,
    pub len: usize,
}

/// RFC 1929 credentials; `Debug` never prints the password.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: Vec<u8>,
    pub password: Vec<u8>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &String::from_utf8_lossy(&self.username))
            .field("password", &"***")
            .finish()
    }
}

/// Where a CONNECT goes. Domains must pass [`check_destination`] after resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Addr(SocketAddr),
    Domain { host: String, port: u16 },
}

/// Method negotiation; succeeds only if user/pass (`0x02`) is offered. Returns the bytes used.
pub fn parse_greeting(buf: &[u8]) -> Result<Option<usize>, SocksReply> {
    if buf.first().is_some_and(|&v| v != VERSION) {
        return Err(SocksReply::Close);
    }
    let Some(&count) = buf.get(1) else {
        return Ok(None);
    };
    let len = 2 + usize::from(count);
    let Some(methods) = buf.get(2..len) else {
        return Ok(None);
    };
    if !methods.contains(&METHOD_USER_PASS) {
        return Err(SocksReply::NoAcceptableMethods);
    }
    Ok(Some(len))
}

pub fn parse_auth(buf: &[u8]) -> Result<Option<Parsed<Credentials>>, SocksReply> {
    if buf.first().is_some_and(|&v| v != AUTH_VERSION) {
        return Err(SocksReply::AuthFailed);
    }
    let Some((username, rest)) = length_prefixed(buf, 1) else {
        return Ok(None);
    };
    let Some((password, len)) = length_prefixed(buf, rest) else {
        return Ok(None);
    };
    if username.is_empty() || password.is_empty() {
        return Err(SocksReply::AuthFailed);
    }
    let value = Credentials {
        username: username.to_vec(),
        password: password.to_vec(),
    };
    Ok(Some(Parsed { value, len }))
}

/// `buf[at]` = length N, then N bytes. Returns the bytes and the offset after them.
fn length_prefixed(buf: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let start = at + 1;
    let end = start + usize::from(*buf.get(at)?);
    Some((buf.get(start..end)?, end))
}

/// CONNECT request; IP destinations are checked here, domains after resolution by the caller.
pub fn parse_request(buf: &[u8]) -> Result<Option<Parsed<Target>>, SocksReply> {
    if buf.first().is_some_and(|&v| v != VERSION) {
        return Err(SocksReply::Close);
    }
    let Some(header) = buf.first_chunk::<REQUEST_HEADER>() else {
        return Ok(None);
    };
    if header[1] != CMD_CONNECT {
        return Err(SocksReply::CommandNotSupported);
    }
    if header[2] != 0 {
        return Err(SocksReply::GeneralFailure);
    }
    let parsed = match header[3] {
        ATYP_V4 => parse_ip::<4>(buf)?,
        ATYP_V6 => parse_ip::<16>(buf)?,
        ATYP_DOMAIN => parse_domain(buf)?,
        _ => return Err(SocksReply::AddressTypeNotSupported),
    };
    Ok(parsed)
}

fn port_at(buf: &[u8], at: usize) -> Option<u16> {
    buf.get(at..at + 2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
}

fn parse_ip<const N: usize>(buf: &[u8]) -> Result<Option<Parsed<Target>>, SocksReply> {
    let end = REQUEST_HEADER + N;
    let (Some(raw), Some(port)) = (buf.get(REQUEST_HEADER..end), port_at(buf, end)) else {
        return Ok(None);
    };
    let ip = match <[u8; 16]>::try_from(raw) {
        Ok(v6) => IpAddr::V6(Ipv6Addr::from(v6)),
        Err(_) => IpAddr::V4(Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3])),
    };
    let addr = SocketAddr::new(ip, port);
    check_destination(addr)?;
    let len = end + 2;
    Ok(Some(Parsed {
        value: Target::Addr(addr),
        len,
    }))
}

fn parse_domain(buf: &[u8]) -> Result<Option<Parsed<Target>>, SocksReply> {
    let Some((raw, end)) = length_prefixed(buf, REQUEST_HEADER) else {
        return Ok(None);
    };
    let Some(port) = port_at(buf, end) else {
        return Ok(None);
    };
    let host = std::str::from_utf8(raw).map_err(|_| SocksReply::GeneralFailure)?;
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(SocksReply::GeneralFailure);
    }
    if port == 0 {
        return Err(SocksReply::NotAllowed);
    }
    let value = Target::Domain {
        host: host.to_owned(),
        port,
    };
    Ok(Some(Parsed {
        value,
        len: end + 2,
    }))
}
