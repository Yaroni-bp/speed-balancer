//! Value rules of protocol 2 (the helper also re-checks channels against live adapters).

use std::collections::HashSet;

use super::{ChannelBytes, ChannelSpec, IpcError};
use crate::exclusions::ExclusionKey;
use crate::settings::LIMIT_BPS;

/// Most channels in one `start`/`update` (and entries in one `pong.channelBytes`).
pub const MAX_CHANNELS: usize = 16;
/// Largest relative weight.
pub const MAX_WEIGHT: u32 = 1_000_000;
/// Most keys in one `setExclusions`.
pub const MAX_EXCLUSIONS: usize = 200;

pub fn validate_specs(specs: &[ChannelSpec]) -> Result<(), IpcError> {
    if specs.is_empty() || specs.len() > MAX_CHANNELS {
        return Err(IpcError::InvalidChannels("count"));
    }
    let mut luids = HashSet::new();
    let mut indexes = HashSet::new();
    for spec in specs {
        if spec.luid == 0 || spec.if_index == 0 {
            return Err(IpcError::InvalidChannels("zero id"));
        }
        if !luids.insert(spec.luid) || !indexes.insert(spec.if_index) {
            return Err(IpcError::InvalidChannels("duplicate id"));
        }
        check_spec_values(spec)?;
    }
    if specs.iter().filter(|s| s.is_default).count() != 1 {
        return Err(IpcError::InvalidChannels("default"));
    }
    Ok(())
}

fn check_spec_values(spec: &ChannelSpec) -> Result<(), IpcError> {
    if !(1..=MAX_WEIGHT).contains(&spec.weight) {
        return Err(IpcError::InvalidChannels("weight"));
    }
    if spec.limit_bps.is_some_and(|bps| !LIMIT_BPS.contains(&bps)) {
        return Err(IpcError::InvalidChannels("limit"));
    }
    if spec.close_flows && spec.healthy {
        return Err(IpcError::InvalidChannels(
            "close flows on a healthy channel",
        ));
    }
    Ok(())
}

/// `setExclusions` keys: count first (before any per-key work), then each key's bytes, then duplicates.
pub fn validate_exclusion_keys(keys: &[String]) -> Result<Vec<ExclusionKey>, IpcError> {
    if keys.len() > MAX_EXCLUSIONS {
        return Err(IpcError::InvalidExclusions("count"));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(keys.len());
    for text in keys {
        let key = ExclusionKey::from_wire(text).ok_or(IpcError::InvalidExclusions("key form"))?;
        if !seen.insert(key.clone()) {
            return Err(IpcError::InvalidExclusions("duplicate key"));
        }
        out.push(key);
    }
    Ok(out)
}

/// `pong.channelBytes`: at most `MAX_CHANNELS` entries with unique LUIDs.
pub fn validate_channel_bytes(entries: &[ChannelBytes]) -> Result<(), IpcError> {
    if entries.len() > MAX_CHANNELS {
        return Err(IpcError::ChannelBytes("count"));
    }
    let mut luids = HashSet::new();
    if entries.iter().all(|e| luids.insert(e.luid)) {
        Ok(())
    } else {
        Err(IpcError::ChannelBytes("duplicate luid"))
    }
}
