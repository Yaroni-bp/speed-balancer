//! Metered connection detection (FR-004) via WinRT `NetworkInformation` connection cost.
//! Blocks on WinRT calls: call via `spawn_blocking`.

use windows::Networking::Connectivity::{ConnectionProfile, NetworkCostType, NetworkInformation};

use sb_core::ids::parse_guid;

use crate::win::guid_u128;

/// True when Windows reports a cost (fixed/variable plan, roaming or over the limit) for the
/// adapter with this GUID. Unknown adapters and WinRT failures count as not metered.
/// Blocks: call via `spawn_blocking`.
pub fn is_metered(guid: &str) -> bool {
    parse_guid(guid).is_some_and(|want| metered_by_guid(want).unwrap_or(false))
}

fn metered_by_guid(want: u128) -> windows::core::Result<bool> {
    let profiles = NetworkInformation::GetConnectionProfiles()?;
    for i in 0..profiles.Size()? {
        let profile = profiles.GetAt(i)?;
        if profile_guid(&profile) == Some(want) && profile_is_metered(&profile)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn profile_guid(profile: &ConnectionProfile) -> Option<u128> {
    let g = profile.NetworkAdapter().ok()?.NetworkAdapterId().ok()?;
    Some(guid_u128(g.data1, g.data2, g.data3, g.data4))
}

fn profile_is_metered(profile: &ConnectionProfile) -> windows::core::Result<bool> {
    let cost = profile.GetConnectionCost()?;
    let kind = cost.NetworkCostType()?;
    Ok(kind == NetworkCostType::Fixed
        || kind == NetworkCostType::Variable
        || cost.Roaming()?
        || cost.OverDataLimit()?)
}
