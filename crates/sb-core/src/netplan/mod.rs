//! Network snapshot model (`netstate.json` v1, contracts/helper-pipe.md) and restore plan.
//! The snapshot is untrusted input for an elevated process (D6): it is only ever matched against what we create.

pub mod ipv6;
pub mod liveness;
mod plan;
#[cfg(test)]
mod tests;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

pub use plan::{Leftovers, LiveNet, LiveRoute, RestoreStep, leftovers, restore_plan};

/// Largest snapshot file accepted or written.
pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
/// The only snapshot version this build reads.
pub const SNAPSHOT_VERSION: u32 = 1;
/// GUID of the product's Wintun adapter; the only adapter a restore may remove.
pub const TUN_GUID: &str = "{6C2B1E0A-5F3D-4A8E-9B27-3D41C8E5A9F0}";

/// True when `guid` names the product's TUN adapter (case and braces ignored).
pub fn is_tun_guid(guid: &str) -> bool {
    let bare = |s: &str| {
        s.trim_start_matches('{')
            .trim_end_matches('}')
            .to_ascii_lowercase()
    };
    bare(guid) == bare(TUN_GUID)
}

/// One of the four capture routes the helper adds on the TUN: IPv4 is relayed, IPv6 is rejected (D27).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapturePrefix {
    /// `0.0.0.0/1`
    Low,
    /// `128.0.0.0/1`
    High,
    /// `::/1`
    V6Low,
    /// `8000::/1`
    V6High,
}

/// IPv4 capture routes, added first.
pub const IPV4_CAPTURE: [CapturePrefix; 2] = [CapturePrefix::Low, CapturePrefix::High];
/// IPv6 reject routes, added after the TUN ULA.
pub const IPV6_CAPTURE: [CapturePrefix; 2] = [CapturePrefix::V6Low, CapturePrefix::V6High];
/// Every prefix a snapshot may name (a v1 snapshot with only the IPv4 pair stays valid).
pub const CAPTURE_PREFIXES: [CapturePrefix; 4] = [
    CapturePrefix::Low,
    CapturePrefix::High,
    CapturePrefix::V6Low,
    CapturePrefix::V6High,
];

/// ULA the helper puts on the TUN so IPv6 to the reject routes has a source there; nothing is ever
/// sent from it to the outside. Implied by the journaled TUN record (fixed address, fixed adapter).
pub const TUN_ULA: Ipv6Addr = Ipv6Addr::new(0xfd53, 0x4241, 0, 0, 0, 0, 0, 1);
pub const TUN_ULA_PREFIX: u8 = 128;

impl CapturePrefix {
    pub const LEN: u8 = 1;

    pub fn dest(self) -> IpAddr {
        match self {
            Self::Low => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            Self::High => IpAddr::V4(Ipv4Addr::new(128, 0, 0, 0)),
            Self::V6Low => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            Self::V6High => IpAddr::V6(Ipv6Addr::new(0x8000, 0, 0, 0, 0, 0, 0, 0)),
        }
    }

    /// Matches a parsed destination + prefix length; anything else is not ours. Families never
    /// mix: an IPv4-mapped IPv6 address is not an IPv4 prefix.
    pub fn from_parts(dest: IpAddr, len: u8) -> Option<Self> {
        CAPTURE_PREFIXES
            .into_iter()
            .find(|p| len == Self::LEN && dest == p.dest())
    }

    /// Parses `"addr/n"` strictly and compares values, so `0::/1` and `::0/1` are `::/1`.
    pub fn parse(text: &str) -> Option<Self> {
        let (addr, len) = text.split_once('/')?;
        Self::from_parts(addr.parse().ok()?, len.parse().ok()?)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "0.0.0.0/1",
            Self::High => "128.0.0.0/1",
            Self::V6Low => "::/1",
            Self::V6High => "8000::/1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IpFamily {
    Ipv4,
    Ipv6,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TunRecord {
    pub guid: String,
    pub luid: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteRecord {
    pub prefix: String,
    pub luid: u64,
}

/// Interface flags: the recorded originals in the snapshot, the current values in [`LiveNet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IfSetting {
    pub luid: u64,
    pub family: IpFamily,
    pub weak_host_send: bool,
    pub forwarding: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Snapshot {
    pub version: u32,
    pub created_at: i64,
    pub helper_pid: u32,
    pub tun: TunRecord,
    pub routes: Vec<RouteRecord>,
    pub if_settings: Vec<IfSetting>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error("snapshot larger than 64 KiB")]
    TooLarge,
    #[error("snapshot is not valid JSON of the expected shape")]
    Malformed,
    #[error("unsupported snapshot version")]
    Version,
}

impl Snapshot {
    /// Reads a snapshot file's bytes: size cap first, then schema, then `version == 1`.
    pub fn parse(bytes: &[u8]) -> Result<Self, SnapshotError> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(SnapshotError::TooLarge);
        }
        let snapshot: Self = serde_json::from_slice(bytes).map_err(|_| SnapshotError::Malformed)?;
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(SnapshotError::Version);
        }
        Ok(snapshot)
    }

    /// Serializes for writing; refuses anything `parse` would reject as too large.
    pub fn encode(&self) -> Result<Vec<u8>, SnapshotError> {
        let bytes = serde_json::to_vec(self).map_err(|_| SnapshotError::Malformed)?;
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(SnapshotError::TooLarge);
        }
        Ok(bytes)
    }
}
