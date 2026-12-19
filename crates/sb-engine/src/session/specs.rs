//! Helper channel specs (D26, D28, L03, L04): the one spec builder, the structural compare, the
//! resend hold-back and the cap edge sent ahead of a structural update (SEC-T052 M1/M2).

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::time::Instant;

use sb_core::api::{ChannelHealth, ChannelId};
use sb_core::flow::weights::RESEND_INTERVAL;
use sb_core::flow::{UpdateKind, classify_update};
use sb_core::ipc::{ChannelSpec, MAX_CHANNELS, validate_specs};

use crate::channels::Registry;
use crate::store::CapPref;

/// One selected, present channel as the spec builder sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecInput {
    pub id: ChannelId,
    pub luid: u64,
    pub if_index: u32,
    /// In the latest eligible set (D26): a backup is sent `false` while a main qualifies.
    pub healthy: bool,
    /// L03 channel limit, sent to the helper as `limitBps`.
    pub limit_bps: Option<u64>,
    /// L04: at its data cap (or `Invalid`): `closeFlows: true` + `healthy: false`.
    pub capped: bool,
}

/// Helper channel set with `weights` (same order as `inputs`), exactly one `isDefault` (the default
/// route channel when it is in the set). `None` when no valid set can be built.
pub(crate) fn build_specs(
    inputs: &[SpecInput],
    weights: &[u32],
    default: Option<&str>,
) -> Option<Vec<ChannelSpec>> {
    let default_idx = default_index(inputs, weights, default)?;
    let specs: Vec<ChannelSpec> = inputs
        .iter()
        .zip(weights)
        .enumerate()
        .map(|(i, (c, &weight))| ChannelSpec {
            luid: c.luid,
            if_index: c.if_index,
            weight,
            healthy: c.healthy && !c.capped,
            is_default: i == default_idx,
            limit_bps: c.limit_bps,
            close_flows: c.capped,
        })
        .collect();
    validate_specs(&specs).ok()?;
    Some(specs)
}

/// The default route channel if present, else the strongest healthy one, else the first.
pub(super) fn default_index(
    inputs: &[SpecInput],
    weights: &[u32],
    default: Option<&str>,
) -> Option<usize> {
    if let Some(i) = default.and_then(|d| inputs.iter().position(|c| c.id == d)) {
        return Some(i);
    }
    let weight = |i: usize| weights.get(i).copied().unwrap_or(0);
    (0..inputs.len()).max_by_key(|&i| (inputs[i].healthy, weight(i), Reverse(i)))
}

/// Same channels, health, default, limits and `closeFlows`. Weights are compared separately through
/// `WeightEstimator::needs_resend` (drift threshold and rate limit).
pub(super) fn same_set(a: &[ChannelSpec], b: &[ChannelSpec]) -> bool {
    let key = |s: &ChannelSpec| {
        let flags = (s.healthy, s.is_default, s.close_flows);
        (s.luid, s.if_index, flags, s.limit_bps)
    };
    a.len() == b.len() && a.iter().map(key).eq(b.iter().map(key))
}

/// A set the helper rejected goes out again unchanged at most once per [`RESEND_INTERVAL`], so a
/// lasting mismatch is not resent every second (qa/security-T026-T027 L2); a changed set goes at once.
pub(super) fn held_back(
    rejected: Option<&(Vec<ChannelSpec>, Instant)>,
    specs: &[ChannelSpec],
    now: Instant,
) -> bool {
    rejected.is_some_and(|(set, at)| {
        same_set(set, specs) && now.saturating_duration_since(*at) < RESEND_INTERVAL
    })
}

/// SEC-T052 M1/M2: the helper's current set with only the cap flags of `next` applied: a flipped
/// `closeFlows`, and `closeFlows: true` for a channel with a cap (`Set` or `Invalid`) about to leave
/// the set. Sent on its own ahead of a structural `next`, so a rejected structural update can't keep
/// a capped channel's flows open. `None` when `next` carries the edge itself (in place) or there is none.
pub(super) fn cap_edge(
    sent: &[ChannelSpec],
    next: &[ChannelSpec],
    cap_luids: &BTreeSet<u64>,
) -> Option<Vec<ChannelSpec>> {
    if sent.is_empty() || classify_update(sent, next) == UpdateKind::InPlace {
        return None;
    }
    let mut edge = sent.to_vec();
    for spec in &mut edge {
        spec.close_flows = match next.iter().find(|n| n.luid == spec.luid) {
            Some(n) => n.close_flows,
            None => spec.close_flows || cap_luids.contains(&spec.luid),
        };
        spec.healthy &= !spec.close_flows;
    }
    (edge != sent).then_some(edge)
}

pub(super) fn weights_of(specs: &[ChannelSpec]) -> Vec<u32> {
    specs.iter().map(|s| s.weight).collect()
}

pub(super) fn healthy_count(specs: &[ChannelSpec]) -> usize {
    specs.iter().filter(|s| s.healthy).count()
}

/// Selected, present channels; `healthy` = member of the registry's latest eligible set.
pub(super) fn spec_inputs(reg: &Registry) -> Vec<SpecInput> {
    let eligible = reg.eligibility();
    reg.entries()
        .filter(|e| e.channel.selected && e.channel.health != ChannelHealth::Disconnected)
        .take(MAX_CHANNELS)
        .map(|e| SpecInput {
            id: e.channel.id.clone(),
            luid: e.luid,
            if_index: e.if_index,
            healthy: eligible.contains(&e.channel.id),
            limit_bps: e.channel.limit_bps,
            capped: reg.is_capped(&e.channel.id),
        })
        .collect()
}

/// LUIDs of channels with a cap configured (`Set` or `Invalid`): closed before they leave the set.
pub(super) fn cap_luids(reg: &Registry) -> BTreeSet<u64> {
    reg.entries()
        .filter(|e| {
            reg.cap_pref(&e.channel.id)
                .is_some_and(|c| c != CapPref::Off)
        })
        .map(|e| e.luid)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(n: u8, healthy: bool) -> SpecInput {
        SpecInput {
            id: format!("ch{n}"),
            luid: u64::from(n),
            if_index: u32::from(n),
            healthy,
            limit_bps: None,
            capped: false,
        }
    }

    #[test]
    fn specs_carry_the_given_weights_and_one_default() {
        let inputs = [input(1, true), input(2, true), input(3, true)];
        let specs = build_specs(&inputs, &[10_240, 2_048, 6_144], Some("ch2")).unwrap();
        assert_eq!(weights_of(&specs), vec![10_240, 2_048, 6_144]);
        let defaults: Vec<bool> = specs.iter().map(|s| s.is_default).collect();
        assert_eq!(defaults, vec![false, true, false]);
    }

    #[test]
    fn missing_default_route_picks_the_strongest_healthy_and_empty_is_none() {
        let inputs = [input(1, false), input(2, true), input(3, true)];
        let specs = build_specs(&inputs, &[9_000, 5_000, 7_000], Some("gone")).unwrap();
        assert_eq!(specs.iter().filter(|s| s.is_default).count(), 1);
        assert!(specs[2].is_default);
        assert!(build_specs(&[], &[], Some("ch1")).is_none());
        assert!(
            build_specs(&inputs, &[0, 1, 1], None).is_none(),
            "invalid weight"
        );
    }

    /// D28: weights are no longer part of the structural key; their drift goes through `needs_resend`.
    #[test]
    fn same_set_compares_structure_only() {
        let ab = [input(1, true), input(2, true)];
        let a = build_specs(&ab, &[1_000, 1_000], Some("ch1")).unwrap();
        let b = build_specs(&ab, &[9_000, 1_000], Some("ch1")).unwrap();
        assert!(same_set(&a, &b));
        let down = [input(1, true), input(2, false)];
        let c = build_specs(&down, &[1_000, 1_000], Some("ch1")).unwrap();
        assert!(!same_set(&a, &c));
    }

    fn specs(inputs: &[SpecInput]) -> Vec<ChannelSpec> {
        build_specs(inputs, &vec![1_000; inputs.len()], Some("ch1")).unwrap()
    }

    /// SEC-T052 M1: a channel with a cap leaving the set closes its flows in place first.
    #[test]
    fn a_capped_channel_leaving_the_set_closes_flows_in_place_first() {
        let sent = specs(&[input(1, true), input(2, true), input(3, true)]);
        let next = specs(&[input(1, true), input(2, true)]);
        let edge = cap_edge(&sent, &next, &BTreeSet::from([3])).unwrap();
        assert_eq!(classify_update(&sent, &edge), UpdateKind::InPlace);
        assert!(edge[2].close_flows && !edge[2].healthy);
        assert_eq!(&edge[..2], &sent[..2]);
        assert!(
            cap_edge(&sent, &next, &BTreeSet::new()).is_none(),
            "no cap, no edge"
        );
    }

    /// SEC-T052 M2: a cap flip with a structural change goes alone first; in place needs no edge.
    #[test]
    fn a_cap_flip_with_a_structural_change_goes_first_and_in_place_needs_none() {
        let sent = specs(&[input(1, true), input(2, true)]);
        let capped = SpecInput {
            capped: true,
            ..input(2, true)
        };
        let next = specs(&[input(1, true), capped.clone(), input(3, true)]);
        let edge = cap_edge(&sent, &next, &BTreeSet::from([2])).unwrap();
        assert_eq!(edge.len(), 2);
        assert!(edge[1].close_flows && !edge[1].healthy);
        let in_place = specs(&[input(1, true), capped]);
        assert!(cap_edge(&sent, &in_place, &BTreeSet::from([2])).is_none());
    }
}
