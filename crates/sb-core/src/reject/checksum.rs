//! Internet checksum (RFC 1071) over the IPv6 pseudo-header (RFC 8200 §8.1) and an upper-layer packet.

/// Checksum for `upper` (its checksum field zero) sent from `src` to `dst` with next header `proto`.
pub(super) fn checksum(src: &[u8; 16], dst: &[u8; 16], proto: u8, upper: &[u8]) -> u16 {
    // Upper-layer lengths here are at most 64 KiB, so the u32 length cannot truncate.
    let len = (upper.len() as u32).to_be_bytes();
    let pseudo = [src.as_slice(), dst.as_slice(), &len, &[0, 0, 0, proto]];
    let sum = pseudo
        .iter()
        .chain(std::iter::once(&upper))
        .fold(0u64, |acc, part| acc + word_sum(part));
    !fold(sum)
}

/// Sum of big-endian 16-bit words; an odd last byte is padded with zero.
fn word_sum(bytes: &[u8]) -> u64 {
    bytes
        .chunks(2)
        .map(|w| u64::from(u16::from_be_bytes([w[0], w.get(1).copied().unwrap_or(0)])))
        .sum()
}

fn fold(mut sum: u64) -> u16 {
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    sum as u16
}
