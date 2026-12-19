use std::fmt;
use std::fmt::Write as _;

use url::Url;

use super::MAX_URL_BYTES;
use crate::api::{AppError, ErrorCode};

const SCHEME: &str = "magnet:";
const BTIH_PREFIX: &str = "urn:btih:";
const HEX_HASH_LEN: usize = 40;
const BASE32_HASH_LEN: usize = 32;

/// A validated magnet link. `Debug` shows only the info-hash (magnets are never logged whole).
#[derive(Clone, PartialEq, Eq)]
pub struct MagnetLink {
    /// 40 lowercase hex chars.
    pub info_hash: String,
    /// The link as given (trimmed), for the torrent engine.
    pub uri: String,
}

impl fmt::Debug for MagnetLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MagnetLink({})", self.info_hash)
    }
}

pub(super) fn has_magnet_scheme(raw: &str) -> bool {
    raw.get(..SCHEME.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(SCHEME))
}

/// Requires an `xt=urn:btih:` with a hex (40) or base32 (32) info-hash; else `invalid_torrent`.
pub fn parse_magnet(raw: &str) -> Result<MagnetLink, AppError> {
    let reject = || AppError::new(ErrorCode::InvalidTorrent);
    let raw = raw.trim();
    if raw.len() > MAX_URL_BYTES || !has_magnet_scheme(raw) {
        return Err(reject());
    }
    let url = Url::parse(raw).map_err(|_| reject())?;
    let info_hash = url
        .query_pairs()
        .filter(|(key, _)| key == "xt")
        .find_map(|(_, value)| btih_to_hex(&value))
        .ok_or_else(reject)?;
    Ok(MagnetLink {
        info_hash,
        uri: raw.to_owned(),
    })
}

fn btih_to_hex(xt: &str) -> Option<String> {
    let prefix = xt.get(..BTIH_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(BTIH_PREFIX) {
        return None;
    }
    let hash = &xt[BTIH_PREFIX.len()..];
    match hash.len() {
        HEX_HASH_LEN if hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Some(hash.to_ascii_lowercase())
        }
        BASE32_HASH_LEN => base32_to_hex(hash),
        _ => None,
    }
}

/// RFC 4648 base32 (no padding) to lowercase hex.
fn base32_to_hex(text: &str) -> Option<String> {
    let mut hex = String::with_capacity(HEX_HASH_LEN);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.chars() {
        let value = match c.to_ascii_uppercase() {
            up @ 'A'..='Z' => u32::from(up) - u32::from('A'),
            digit @ '2'..='7' => u32::from(digit) - u32::from('2') + 26,
            _ => return None,
        };
        acc = (acc << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            write!(hex, "{:02x}", (acc >> bits) & 0xff).ok()?;
            acc &= (1 << bits) - 1;
        }
    }
    Some(hex)
}
