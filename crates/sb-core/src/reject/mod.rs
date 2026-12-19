//! IPv6 reject packets for System-wide (fix SW-6, ARCHITECTURE §15.8, D27): a TCP RST for a SYN and an
//! ICMPv6 destination-unreachable for anything else, so apps fall back to IPv4 at once. The input comes
//! from any program on the PC and is parsed in the elevated helper: every offset is bounds-checked and
//! nothing is allocated from header values.

mod checksum;
mod limit;
#[cfg(test)]
mod tests;

use std::net::Ipv6Addr;

use checksum::checksum;
pub use limit::TokenBucket;

/// Fixed IPv6 header size.
pub const IPV6_HEADER: usize = 40;
/// Largest quote of the invoking packet: the ICMPv6 error must fit the 1280-byte minimum MTU (RFC 4443 §3.1).
pub const MAX_QUOTE: usize = 1280 - IPV6_HEADER - ICMP_HEADER;
/// Most extension headers walked before the packet is ignored.
pub const MAX_EXT_HEADERS: usize = 8;

const ICMP_HEADER: usize = 8;
const TCP_HEADER: usize = 20;
const UDP_HEADER: usize = 8;
const HOP_LIMIT: u8 = 64;
const IPV6_VERSION: u8 = 6;

const PROTO_TCP: u8 = 6;
const PROTO_UDP: u8 = 17;
const PROTO_ICMPV6: u8 = 58;
const EXT_HOP_BY_HOP: u8 = 0;
const EXT_ROUTING: u8 = 43;
const EXT_FRAGMENT: u8 = 44;
const EXT_AUTH: u8 = 51;
const EXT_DEST_OPTS: u8 = 60;
const EXT_MOBILITY: u8 = 135;
const EXT_HIP: u8 = 139;
const EXT_SHIM6: u8 = 140;

const TCP_CHECKSUM_AT: usize = 16;
const ICMP_CHECKSUM_AT: usize = 2;
const TCP_FIN: u8 = 0x01;
const TCP_SYN: u8 = 0x02;
const TCP_RST: u8 = 0x04;
const TCP_ACK: u8 = 0x10;

const ICMP_DEST_UNREACHABLE: u8 = 1;
const ICMP_ADMIN_PROHIBITED: u8 = 1;
/// ICMPv6 types below this are errors and never answered (RFC 4443 §2.4(e)).
const ICMP_FIRST_INFO: u8 = 128;
/// Router/neighbor discovery and redirect: link-local signalling, never answered.
const ICMP_ND_TYPES: std::ops::RangeInclusive<u8> = 133..=137;

/// A reply to write back into the TUN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// TCP RST for a SYN (not rate-limited: one per SYN, no amplification).
    Rst(Vec<u8>),
    /// ICMPv6 destination unreachable (the caller rate-limits these).
    Unreachable(Vec<u8>),
}

/// The reply for one IPv6 packet read from the TUN, or `None` when it must go unanswered.
pub fn reply(packet: &[u8]) -> Option<Reply> {
    let parsed = parse(packet)?;
    if parsed.proto == PROTO_TCP {
        rst(&parsed).map(Reply::Rst)
    } else {
        unreachable(&parsed).map(Reply::Unreachable)
    }
}

/// RST+ACK answering an IPv6 TCP SYN (RFC 9293 §3.10.7.1, CLOSED state); `None` for anything else.
#[cfg(test)]
pub(crate) fn tcp_rst_v6(packet: &[u8]) -> Option<Vec<u8>> {
    rst(&parse(packet)?)
}

/// ICMPv6 type 1 code 1 quoting the packet (≤ [`MAX_QUOTE`] bytes); `None` for TCP (SYNs get a
/// RST, other segments nothing) and for everything RFC 4443 §2.4(e) forbids answering.
#[cfg(test)]
pub(crate) fn icmp6_unreachable(packet: &[u8]) -> Option<Vec<u8>> {
    unreachable(&parse(packet)?)
}

/// A packet that may be answered: addresses checked, extension headers walked.
struct Parsed<'a> {
    /// The packet bounded by its payload length (trailing buffer bytes are never quoted).
    packet: &'a [u8],
    src: [u8; 16],
    dst: [u8; 16],
    proto: u8,
    /// Upper-layer header and data.
    upper: &'a [u8],
}

fn parse(buf: &[u8]) -> Option<Parsed<'_>> {
    let header = buf.get(..IPV6_HEADER)?;
    if header[0] >> 4 != IPV6_VERSION {
        return None;
    }
    let payload_len = usize::from(u16::from_be_bytes([header[4], header[5]]));
    let packet = buf.get(..IPV6_HEADER + payload_len)?;
    let src: [u8; 16] = header[8..24].try_into().ok()?;
    let dst: [u8; 16] = header[24..40].try_into().ok()?;
    if !may_answer(Ipv6Addr::from(src), Ipv6Addr::from(dst)) {
        return None;
    }
    let (proto, at) = walk(packet, header[6])?;
    let upper = packet.get(at..)?;
    (upper.len() >= min_upper_len(proto)).then_some(Parsed {
        packet,
        src,
        dst,
        proto,
        upper,
    })
}

/// RFC 4443 §2.4(e): never answer multicast destinations or sources that do not name one node.
fn may_answer(src: Ipv6Addr, dst: Ipv6Addr) -> bool {
    let bad_src = src.is_unspecified() || src.is_multicast() || src.is_loopback();
    let bad_dst = dst.is_unspecified() || dst.is_multicast();
    !bad_src && !bad_dst
}

enum Header {
    Upper,
    Ext(usize),
    Ignore,
}

/// Length of an extension header from its first two bytes. Fragments are ignored: a non-first
/// fragment has no upper-layer header, and a fragmented SYN cannot be acknowledged correctly.
fn classify(next: u8, rest: &[u8]) -> Header {
    let len_byte = rest.get(1).map(|b| usize::from(*b));
    match next {
        EXT_HOP_BY_HOP | EXT_ROUTING | EXT_DEST_OPTS | EXT_MOBILITY | EXT_HIP | EXT_SHIM6 => {
            len_byte.map_or(Header::Ignore, |l| Header::Ext((l + 1) * 8))
        }
        EXT_AUTH => len_byte.map_or(Header::Ignore, |l| Header::Ext((l + 2) * 4)),
        EXT_FRAGMENT => Header::Ignore,
        _ => Header::Upper,
    }
}

/// Upper-layer protocol and its offset; `None` when truncated or longer than [`MAX_EXT_HEADERS`].
fn walk(packet: &[u8], first: u8) -> Option<(u8, usize)> {
    let (mut next, mut at) = (first, IPV6_HEADER);
    for _ in 0..=MAX_EXT_HEADERS {
        let rest = packet.get(at..)?;
        match classify(next, rest) {
            Header::Upper => return Some((next, at)),
            Header::Ext(len) => {
                next = *rest.first()?;
                at = at.checked_add(len)?;
            }
            Header::Ignore => return None,
        }
    }
    None
}

fn min_upper_len(proto: u8) -> usize {
    match proto {
        PROTO_TCP => TCP_HEADER,
        PROTO_UDP => UDP_HEADER,
        PROTO_ICMPV6 => 4,
        _ => 0,
    }
}

fn rst(p: &Parsed<'_>) -> Option<Vec<u8>> {
    if p.proto != PROTO_TCP {
        return None;
    }
    // `parse` guarantees a full 20-byte header for TCP.
    let tcp = p.upper;
    let flags = tcp[13];
    if flags & (TCP_SYN | TCP_ACK | TCP_RST) != TCP_SYN {
        return None;
    }
    let data_offset = usize::from(tcp[12] >> 4) * 4;
    if data_offset < TCP_HEADER || data_offset > tcp.len() {
        return None;
    }
    // SYN and FIN each take one sequence number; the length is bounded by the 16-bit payload length.
    let seg_len = 1 + (tcp.len() - data_offset) + usize::from(flags & TCP_FIN);
    let seq = u32::from_be_bytes([tcp[4], tcp[5], tcp[6], tcp[7]]);
    let ack = seq.wrapping_add(u32::try_from(seg_len).ok()?);
    let mut seg = [0u8; TCP_HEADER];
    seg[0..2].copy_from_slice(&tcp[2..4]);
    seg[2..4].copy_from_slice(&tcp[0..2]);
    seg[8..12].copy_from_slice(&ack.to_be_bytes());
    seg[12] = 5 << 4;
    seg[13] = TCP_RST | TCP_ACK;
    Some(build(p, PROTO_TCP, [&seg, &[]]))
}

fn unreachable(p: &Parsed<'_>) -> Option<Vec<u8>> {
    if p.proto == PROTO_TCP || is_unanswerable_icmp(p) {
        return None;
    }
    let quote = &p.packet[..p.packet.len().min(MAX_QUOTE)];
    let head = [
        ICMP_DEST_UNREACHABLE,
        ICMP_ADMIN_PROHIBITED,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    Some(build(p, PROTO_ICMPV6, [&head, quote]))
}

fn is_unanswerable_icmp(p: &Parsed<'_>) -> bool {
    // `parse` guarantees at least 4 bytes for ICMPv6.
    p.proto == PROTO_ICMPV6 && (p.upper[0] < ICMP_FIRST_INFO || ICMP_ND_TYPES.contains(&p.upper[0]))
}

/// IPv6 header with the original addresses swapped, then the upper-layer `parts` (checksum field
/// zero), then the checksum. The total is at most 40 + 8 + [`MAX_QUOTE`] bytes.
fn build(p: &Parsed<'_>, proto: u8, parts: [&[u8]; 2]) -> Vec<u8> {
    let [head, body] = parts;
    let upper_len = head.len() + body.len();
    let mut out = Vec::with_capacity(IPV6_HEADER + upper_len);
    out.extend_from_slice(&[IPV6_VERSION << 4, 0, 0, 0]);
    // Bounded by MAX_QUOTE + 8, so it always fits 16 bits.
    out.extend_from_slice(&(upper_len as u16).to_be_bytes());
    out.extend_from_slice(&[proto, HOP_LIMIT]);
    out.extend_from_slice(&p.dst);
    out.extend_from_slice(&p.src);
    out.extend_from_slice(head);
    out.extend_from_slice(body);
    let sum = checksum(&p.dst, &p.src, proto, &out[IPV6_HEADER..]);
    let at = IPV6_HEADER
        + if proto == PROTO_TCP {
            TCP_CHECKSUM_AT
        } else {
            ICMP_CHECKSUM_AT
        };
    out[at..at + 2].copy_from_slice(&sum.to_be_bytes());
    out
}
