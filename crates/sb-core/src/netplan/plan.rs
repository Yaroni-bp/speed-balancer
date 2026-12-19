//! Restore plan: undo only what the helper itself created, and only where it is still in place.

use std::collections::HashSet;
use std::net::IpAddr;

use super::{CapturePrefix, IfSetting, IpFamily, Snapshot, is_tun_guid};

/// One IPv4 or IPv6 route as it exists now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveRoute {
    pub dest: IpAddr,
    pub prefix_len: u8,
    pub luid: u64,
}

/// What the system looks like now (read by winnet).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveNet {
    /// LUID of the present adapter whose GUID is [`super::TUN_GUID`], if any.
    pub tun_luid: Option<u64>,
    pub routes: Vec<LiveRoute>,
    /// Current flag values per interface.
    pub if_settings: Vec<IfSetting>,
    /// LUIDs of the present physical adapters (never loopback, virtual or the TUN): the only
    /// adapters whose flags a restore may touch.
    pub physical_luids: Vec<u64>,
    /// [`super::TUN_ULA`] is assigned to the adapter `tun_luid` names.
    pub tun_ula: bool,
}

/// Steps in execution order: routes, then the TUN ULA, then the adapter, then interface flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStep {
    DeleteRoute {
        prefix: CapturePrefix,
        luid: u64,
    },
    /// Remove [`super::TUN_ULA`] from the product TUN.
    RemoveUla {
        luid: u64,
    },
    RemoveTun {
        luid: u64,
    },
    /// Turn `weakHostSend` back on. Forwarding is never turned on again: a forged snapshot could
    /// otherwise make the elevated helper route the LAN through this PC; off fails safe.
    RevertIfSetting {
        luid: u64,
        family: IpFamily,
    },
}

/// What the app's leftover check found; counts of pending restore steps by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Leftovers {
    pub tun: bool,
    pub routes: usize,
    pub ula: bool,
    pub if_settings: usize,
}

impl Leftovers {
    pub fn is_empty(&self) -> bool {
        !self.tun && self.routes == 0 && !self.ula && self.if_settings == 0
    }
}

pub fn restore_plan(snapshot: &Snapshot, live: &LiveNet) -> Vec<RestoreStep> {
    let mut steps = route_steps(snapshot, live);
    // The ULA is only ever added after the TUN LUID is journaled, so the recorded LUID must match.
    if let Some(luid) = recorded_tun(snapshot, live).filter(|_| live.tun_ula) {
        steps.push(RestoreStep::RemoveUla { luid });
    }
    // winnet finds this adapter by the TUN_GUID constant, so the snapshot cannot point it elsewhere;
    // matching by GUID alone also covers a crash before the snapshot recorded the new LUID.
    if let Some(luid) = live.tun_luid {
        steps.push(RestoreStep::RemoveTun { luid });
    }
    steps.extend(if_setting_steps(snapshot, live));
    steps
}

/// Same predicates as [`restore_plan`], so "restore needed" always means Restore has work to do.
pub fn leftovers(snapshot: &Snapshot, live: &LiveNet) -> Leftovers {
    let mut found = Leftovers::default();
    for step in restore_plan(snapshot, live) {
        match step {
            RestoreStep::DeleteRoute { .. } => found.routes += 1,
            RestoreStep::RemoveUla { .. } => found.ula = true,
            RestoreStep::RemoveTun { .. } => found.tun = true,
            RestoreStep::RevertIfSetting { .. } => found.if_settings += 1,
        }
    }
    found
}

/// The recorded TUN LUID, when the record is ours and is the adapter present now.
fn recorded_tun(snapshot: &Snapshot, live: &LiveNet) -> Option<u64> {
    let luid = snapshot.tun.luid;
    (is_tun_guid(&snapshot.tun.guid) && live.tun_luid == Some(luid)).then_some(luid)
}

fn route_steps(snapshot: &Snapshot, live: &LiveNet) -> Vec<RestoreStep> {
    let Some(tun_luid) = recorded_tun(snapshot, live) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    snapshot
        .routes
        .iter()
        .filter(|r| r.luid == tun_luid)
        .filter_map(|r| CapturePrefix::parse(&r.prefix))
        .filter(|p| seen.insert(*p) && route_is_live(live, *p, tun_luid))
        .map(|prefix| RestoreStep::DeleteRoute {
            prefix,
            luid: tun_luid,
        })
        .collect()
}

fn route_is_live(live: &LiveNet, prefix: CapturePrefix, luid: u64) -> bool {
    live.routes
        .iter()
        .any(|r| r.luid == luid && CapturePrefix::from_parts(r.dest, r.prefix_len) == Some(prefix))
}

fn if_setting_steps(snapshot: &Snapshot, live: &LiveNet) -> Vec<RestoreStep> {
    let mut seen = HashSet::new();
    snapshot
        .if_settings
        .iter()
        .filter(|orig| live.physical_luids.contains(&orig.luid))
        .filter(|orig| seen.insert((orig.luid, orig.family)))
        .filter_map(|orig| revert_step(orig, live))
        .collect()
}

/// Reverted only if weakHostSend was on originally and is still off now (the value the helper set).
fn revert_step(orig: &IfSetting, live: &LiveNet) -> Option<RestoreStep> {
    let now = live
        .if_settings
        .iter()
        .find(|s| s.luid == orig.luid && s.family == orig.family)?;
    (orig.weak_host_send && !now.weak_host_send).then_some(RestoreStep::RevertIfSetting {
        luid: orig.luid,
        family: orig.family,
    })
}
