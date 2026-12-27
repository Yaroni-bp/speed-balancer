//! First message of an incoming torrent peer (BEP 3), checked before anything else sees the peer.
//! Encrypted (MSE) handshakes do not match the prefix and are refused.

use std::ops::Range;

pub const HANDSHAKE_LEN: usize = 68;
/// Length byte 19 and the protocol name.
const PREFIX: &[u8] = b"\x13BitTorrent protocol";
const INFO_HASH: Range<usize> = 28..48;

/// Raw 20-byte (v1) info-hash; when it comes from a peer it is never logged (S6-7).
pub type InfoHash = [u8; 20];

/// The info-hash the peer asks for; `None` when this is not a plain BitTorrent handshake.
pub fn parse_handshake(bytes: &[u8; HANDSHAKE_LEN]) -> Option<InfoHash> {
    if !bytes.starts_with(PREFIX) {
        return None;
    }
    bytes[INFO_HASH].try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every field has its own byte value, so a wrong offset shows.
    fn handshake() -> [u8; HANDSHAKE_LEN] {
        let mut bytes = [0xEE; HANDSHAKE_LEN];
        bytes[..20].copy_from_slice(PREFIX);
        bytes[20..28].fill(0xAA);
        bytes[28..48].fill(0xBB);
        bytes
    }

    #[test]
    fn takes_the_info_hash_and_nothing_around_it() {
        assert_eq!(parse_handshake(&handshake()), Some([0xBB; 20]));
    }

    #[test]
    fn refuses_any_change_in_the_prefix() {
        for i in 0..PREFIX.len() {
            let mut bytes = handshake();
            bytes[i] ^= 1;
            assert_eq!(parse_handshake(&bytes), None, "byte {i}");
        }
        assert_eq!(parse_handshake(&[0; HANDSHAKE_LEN]), None);
    }
}
