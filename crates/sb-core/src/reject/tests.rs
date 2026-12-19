use std::time::{Duration, Instant};

use super::*;

const SRC: [u8; 16] = [
    0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01,
];
const DST: [u8; 16] = [
    0x26, 0x06, 0x47, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11,
];
const UDP: u8 = 17;
const TCP: u8 = 6;
const ICMP: u8 = 58;
const DEST_OPTS: u8 = 60;

/// An IPv6 packet whose payload length matches `payload`.
fn packet(src: [u8; 16], dst: [u8; 16], next: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x60, 0, 0, 0];
    p.extend_from_slice(&u16::try_from(payload.len()).unwrap().to_be_bytes());
    p.extend_from_slice(&[next, 64]);
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(payload);
    p
}

/// A TCP segment 50000 -> 443 with `flags`, `seq` and `data` (checksum not needed by the parser).
fn tcp(flags: u8, seq: u32, data: &[u8]) -> Vec<u8> {
    let mut t = vec![0xc3, 0x50, 0x01, 0xbb];
    t.extend_from_slice(&seq.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 0, 5 << 4, flags, 0xff, 0xff, 0, 0, 0, 0]);
    t.extend_from_slice(data);
    t
}

fn udp(len: usize) -> Vec<u8> {
    let mut u = vec![0xd4, 0x31, 0x00, 0x35, 0, 0, 0, 0];
    u.resize(len.max(8), 0xab);
    u
}

fn syn_packet(seq: u32) -> Vec<u8> {
    packet(SRC, DST, TCP, &tcp(0x02, seq, &[]))
}

/// Independent check (not the module's routine): one's-complement sum over pseudo-header and the
/// upper layer, checksum included, must be 0xffff.
fn checksum_valid(reply: &[u8]) -> bool {
    let upper = &reply[40..];
    let mut bytes = reply[8..40].to_vec();
    bytes.extend_from_slice(&u32::try_from(upper.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(&[0, 0, 0, reply[6]]);
    bytes.extend_from_slice(upper);
    if !bytes.len().is_multiple_of(2) {
        bytes.push(0);
    }
    let mut sum: u32 = 0;
    for pair in bytes.chunks(2) {
        sum += u32::from(pair[0]) << 8 | u32::from(pair[1]);
        sum = (sum & 0xffff) + (sum >> 16);
    }
    sum == 0xffff
}

fn assert_swapped(reply: &[u8]) {
    assert_eq!(reply[0] >> 4, 6);
    assert_eq!(
        &reply[8..24],
        &DST,
        "reply source is the original destination"
    );
    assert_eq!(
        &reply[24..40],
        &SRC,
        "reply destination is the original source"
    );
    let payload = usize::from(u16::from_be_bytes([reply[4], reply[5]]));
    assert_eq!(payload + 40, reply.len());
}

fn no_reply(p: &[u8]) {
    assert_eq!(tcp_rst_v6(p), None, "rst for {p:?}");
    assert_eq!(icmp6_unreachable(p), None, "icmp for {p:?}");
    assert_eq!(reply(p), None, "reply for {p:?}");
}

#[test]
fn rst_answers_a_syn_per_rfc_9293() {
    let rst = tcp_rst_v6(&syn_packet(1000)).unwrap();
    assert_eq!(rst.len(), 60);
    assert_swapped(&rst);
    assert_eq!(rst[6], TCP);
    let seg = &rst[40..];
    assert_eq!(&seg[0..4], &[0x01, 0xbb, 0xc3, 0x50], "ports swapped");
    assert_eq!(&seg[4..8], &[0, 0, 0, 0], "seq = 0");
    assert_eq!(u32::from_be_bytes(seg[8..12].try_into().unwrap()), 1001);
    assert_eq!(seg[12] >> 4, 5);
    assert_eq!(seg[13], 0x14, "RST|ACK");
    assert!(checksum_valid(&rst));
    assert_eq!(reply(&syn_packet(1000)), Some(Reply::Rst(rst)));
}

#[test]
fn rst_ack_counts_syn_data_and_fin_and_wraps() {
    let p = packet(SRC, DST, TCP, &tcp(0x03, u32::MAX - 2, b"hello"));
    let rst = tcp_rst_v6(&p).unwrap();
    // SYN (1) + 5 data bytes + FIN (1) past u32::MAX - 2 wraps to 4.
    assert_eq!(u32::from_be_bytes(rst[48..52].try_into().unwrap()), 4);
    assert!(checksum_valid(&rst));
}

#[test]
fn non_syn_tcp_gets_no_reply_at_all() {
    // ACK, SYN+ACK, RST, SYN+RST, FIN, PSH+ACK, no flags.
    for flags in [0x10, 0x12, 0x04, 0x06, 0x01, 0x18, 0x00] {
        no_reply(&packet(SRC, DST, TCP, &tcp(flags, 7, &[])));
    }
    // A SYN is answered by RST only, never by ICMP.
    assert_eq!(icmp6_unreachable(&syn_packet(1)), None);
}

#[test]
fn bad_tcp_data_offset_gets_no_reply() {
    for offset in [0u8, 4, 6, 15] {
        let mut seg = tcp(0x02, 1, &[]);
        seg[12] = offset << 4;
        no_reply(&packet(SRC, DST, TCP, &seg));
    }
}

#[test]
fn udp_gets_icmp_unreachable_with_full_quote() {
    let p = packet(SRC, DST, UDP, &udp(100));
    let icmp = icmp6_unreachable(&p).unwrap();
    assert_swapped(&icmp);
    assert_eq!(icmp[6], ICMP);
    assert_eq!((icmp[40], icmp[41]), (1, 1), "type 1 code 1");
    assert_eq!(&icmp[44..48], &[0, 0, 0, 0]);
    assert_eq!(&icmp[48..], p.as_slice());
    assert!(checksum_valid(&icmp));
    assert_eq!(reply(&p), Some(Reply::Unreachable(icmp)));
}

#[test]
fn max_size_packet_quote_is_capped_at_1232() {
    let p = packet(SRC, DST, UDP, &udp(65_535 - 40));
    assert_eq!(p.len(), 65_535);
    let icmp = icmp6_unreachable(&p).unwrap();
    assert_eq!(icmp.len(), 1280);
    assert_eq!(&icmp[48..], &p[..MAX_QUOTE]);
    assert!(checksum_valid(&icmp));
}

#[test]
fn bytes_past_the_payload_length_are_never_quoted() {
    let mut p = packet(SRC, DST, UDP, &udp(8));
    let exact = p.len();
    p.extend_from_slice(&[0xee; 32]);
    let icmp = icmp6_unreachable(&p).unwrap();
    assert_eq!(icmp.len(), 48 + exact);
}

#[test]
fn payload_length_beyond_the_buffer_gets_no_reply() {
    let mut p = packet(SRC, DST, UDP, &udp(8));
    p[4..6].copy_from_slice(&9u16.to_be_bytes());
    no_reply(&p);
    p[4..6].copy_from_slice(&u16::MAX.to_be_bytes());
    no_reply(&p);
}

#[test]
fn every_short_length_is_safe() {
    let syn = syn_packet(5);
    let dgram = packet(SRC, DST, UDP, &udp(8));
    for len in 0..=60 {
        // Truncated buffers keep the original payload length, so they never fit.
        if len < syn.len() {
            no_reply(&syn[..len]);
        }
        if len < dgram.len() {
            no_reply(&dgram[..len]);
        }
        // Same lengths with the payload length shrunk to fit: still no panic, bounded output.
        let mut fitted = syn.clone();
        fitted.truncate(len);
        if len >= 40 {
            fitted[4..6].copy_from_slice(&u16::try_from(len - 40).unwrap().to_be_bytes());
        }
        let out = reply(&fitted);
        assert!(len == 60 || out.is_none(), "len {len}: {out:?}");
    }
}

#[test]
fn non_ipv6_version_gets_no_reply() {
    let mut p = packet(SRC, DST, UDP, &udp(8));
    p[0] = 0x45;
    no_reply(&p);
}

/// `count` destination-options headers (8 bytes each) followed by a UDP datagram.
fn chained(count: usize) -> Vec<u8> {
    let mut payload = Vec::new();
    for i in 0..count {
        let next = if i + 1 == count { UDP } else { DEST_OPTS };
        payload.extend_from_slice(&[next, 0, 1, 4, 0, 0, 0, 0]);
    }
    payload.extend_from_slice(&udp(8));
    let first = if count == 0 { UDP } else { DEST_OPTS };
    packet(SRC, DST, first, &payload)
}

#[test]
fn extension_header_chain_stops_after_eight() {
    assert!(icmp6_unreachable(&chained(8)).is_some());
    no_reply(&chained(9));
    no_reply(&chained(40));
}

#[test]
fn truncated_extension_headers_get_no_reply() {
    // Hop-by-hop header with no length byte.
    no_reply(&packet(SRC, DST, 0, &[UDP]));
    // Length byte claims 2 KiB but the packet ends.
    no_reply(&packet(SRC, DST, 0, &[UDP, 255, 0, 0, 0, 0, 0, 0]));
    // Authentication header claiming more than is present.
    no_reply(&packet(SRC, DST, 51, &[UDP, 10, 0, 0, 0, 0, 0, 0]));
    // Extension header followed by a truncated UDP header.
    no_reply(&packet(
        SRC,
        DST,
        DEST_OPTS,
        &[UDP, 0, 1, 4, 0, 0, 0, 0, 1, 2],
    ));
}

#[test]
fn extension_headers_are_skipped_to_the_upper_layer() {
    // Authentication header (len 1 = 12 bytes) before a TCP SYN.
    let mut payload = vec![TCP, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    payload.extend_from_slice(&tcp(0x02, 41, &[]));
    let rst = tcp_rst_v6(&packet(SRC, DST, 51, &payload)).unwrap();
    assert_eq!(u32::from_be_bytes(rst[48..52].try_into().unwrap()), 42);
}

#[test]
fn fragments_get_no_reply() {
    let mut payload = vec![UDP, 0, 0, 0, 0, 0, 0, 1];
    payload.extend_from_slice(&udp(8));
    no_reply(&packet(SRC, DST, 44, &payload));
}

fn icmp_message(kind: u8) -> Vec<u8> {
    packet(SRC, DST, ICMP, &[kind, 0, 0, 0, 0, 0, 0, 0])
}

#[test]
fn icmp_errors_and_neighbor_discovery_get_no_reply() {
    for kind in [0, 1, 2, 3, 4, 127, 133, 134, 135, 136, 137] {
        no_reply(&icmp_message(kind));
    }
    let echo = icmp6_unreachable(&icmp_message(128)).unwrap();
    assert!(checksum_valid(&echo));
}

#[test]
fn rfc_4443_forbidden_addresses_get_no_reply() {
    let multicast = [0xff, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let unspecified = [0u8; 16];
    let mut loopback = [0u8; 16];
    loopback[15] = 1;
    for (src, dst) in [
        (SRC, multicast),
        (SRC, unspecified),
        (unspecified, DST),
        (multicast, DST),
        (loopback, DST),
    ] {
        no_reply(&packet(src, dst, UDP, &udp(8)));
        no_reply(&packet(src, dst, TCP, &tcp(0x02, 1, &[])));
    }
}

/// Deterministic xorshift, so failures reproduce.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn random_packets_never_panic_and_replies_are_well_formed() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..20_000 {
        let len = (rng.next() % 1600) as usize;
        let mut p: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if len >= 40 {
            p[0] = 0x60;
            p[8..24].copy_from_slice(&SRC);
            p[24..40].copy_from_slice(&DST);
            let fit = u16::try_from(len - 40).unwrap();
            let payload = if rng.next().is_multiple_of(4) {
                rng.next() as u16
            } else {
                fit
            };
            p[4..6].copy_from_slice(&payload.to_be_bytes());
            p[6] = [0, 6, 17, 43, 44, 51, 58, 60][(rng.next() % 8) as usize];
        }
        let Some(r) = reply(&p) else { continue };
        let (Reply::Rst(out) | Reply::Unreachable(out)) = r;
        assert!(out.len() <= 1280);
        assert_swapped(&out);
        assert!(checksum_valid(&out));
    }
}

#[test]
fn token_bucket_drops_excess_and_refills() {
    let t0 = Instant::now();
    let mut bucket = TokenBucket::new(1000, t0);
    assert_eq!((0..1500).filter(|_| bucket.allow(t0)).count(), 1000);
    assert!(!bucket.allow(t0 + Duration::from_micros(500)));
    assert!(bucket.allow(t0 + Duration::from_millis(1)));
    let later = t0 + Duration::from_secs(10);
    assert_eq!((0..1500).filter(|_| bucket.allow(later)).count(), 1000);
}
