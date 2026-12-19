//! How the helper applies a protocol-2 `update` (contracts/helper-pipe.md): which changes are structural and
//! which channels' open flows `closeFlows` closes. Both take already validated sets (unique LUIDs).

use crate::ipc::ChannelSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateKind {
    /// Same LUIDs with the same `ifIndex` and default: weight, limit, health or `closeFlows` changes only.
    InPlace,
    /// A LUID added or removed, an `ifIndex` changed or `isDefault` moved (handled as in protocol 1).
    Structural,
}

/// Order does not matter: the same channels in another order are still in place.
pub fn classify_update(old: &[ChannelSpec], new: &[ChannelSpec]) -> UpdateKind {
    let same_channel = |n: &ChannelSpec| {
        old.iter()
            .any(|o| o.luid == n.luid && o.if_index == n.if_index && o.is_default == n.is_default)
    };
    if old.len() == new.len() && new.iter().all(same_channel) {
        UpdateKind::InPlace
    } else {
        UpdateKind::Structural
    }
}

/// LUIDs whose open flows close now: `closeFlows: true` in `new` while the previous spec of that LUID had
/// `false` or did not exist. Matching by LUID keeps the flag across structural rebuilds; a repeated `true`
/// and `true -> false` close nothing.
pub fn closing_luids(old: &[ChannelSpec], new: &[ChannelSpec]) -> Vec<u64> {
    let was_closing = |luid: u64| old.iter().any(|o| o.luid == luid && o.close_flows);
    new.iter()
        .filter(|n| n.close_flows && !was_closing(n.luid))
        .map(|n| n.luid)
        .collect()
}
