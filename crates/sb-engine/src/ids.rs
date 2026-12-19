//! Random ids and tokens from the OS CSPRNG (`aws_lc_rs::rand::SystemRandom`).

use std::fmt::Write as _;

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
pub use sb_core::ids::is_uuid;

use crate::error::EngineError;

const UUID_BYTES: usize = 16;

fn fill(bytes: &mut [u8]) -> Result<(), EngineError> {
    SystemRandom::new()
        .fill(bytes)
        .map_err(|_| EngineError::Internal("system random unavailable"))
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Random UUID v4, lowercase and hyphenated.
pub fn uuid_v4() -> Result<String, EngineError> {
    let mut b = [0u8; UUID_BYTES];
    fill(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex = to_hex(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// `n_bytes` random bytes as lowercase hex (`2 * n_bytes` chars).
pub fn random_hex(n_bytes: usize) -> Result<String, EngineError> {
    let mut bytes = vec![0u8; n_bytes];
    fill(&mut bytes)?;
    Ok(to_hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_v4_has_version_and_variant_bits() {
        let id = uuid_v4().unwrap();
        assert!(is_uuid(&id), "{id}");
        assert_eq!(&id[14..15], "4");
        assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"), "{id}");
        assert_ne!(id, uuid_v4().unwrap());
    }

    #[test]
    fn random_hex_has_two_chars_per_byte() {
        assert_eq!(random_hex(16).unwrap().len(), 32);
    }
}
