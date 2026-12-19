//! Network side of `start` / `update` / session end: channel check, TUN, flags, IPv4 routes, IPv6 reject
//! capture (ULA + routes, or a watched skip), each journaled first. Blocking FFI runs in `block_in_place`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use sb_core::exclusions::ExclusionKey;
use sb_core::flow::{UpdateKind, classify_update};
use sb_core::ipc::ChannelSpec;
use sb_core::netplan::ipv6::{self, Ipv6Plan, UlaOutcome, capture_required, ipv6_plan};
use sb_core::netplan::{CapturePrefix, IPV4_CAPTURE, IPV6_CAPTURE, IpFamily};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, block_in_place};
use winnet::pinned::Egress;
use winnet::routes::Ipv6Watch;
use winnet::statedir::StateDir;
use winnet::{adapters, ifsettings, routes};

use crate::flows::{self, SharedChannels};
use crate::owner::Owners;
use crate::restore;
use crate::snapshot::Journal;
use crate::tun::Tun;

/// What a session needs to change the network.
pub struct Ctx {
    pub dir: &'static StateDir,
    /// The helper's own install dir (`wintun.dll` comes from here).
    pub own_dir: PathBuf,
    pub channels: SharedChannels,
    pub flows: Arc<AtomicU32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyError {
    /// The channel set does not match live physical adapters (reply only, the session goes on).
    Invalid(&'static str),
    /// The adapter could not be created (exit 10).
    Driver,
    /// A route, flag or snapshot write failed (exit 11 on start).
    Apply(&'static str),
}

/// What a session has changed so far; a running session has the first three.
#[derive(Default)]
pub struct Active {
    journal: Option<Journal>,
    tun: Option<Tun>,
    packet_loop: Option<JoinHandle<()>>,
    /// Set while IPv6 capture is skipped (D27 deviation); the skip is re-checked until it ends.
    ipv6_skipped: Option<Ipv6Skip>,
    /// The packet loop's channel state; holds the excluded set (memory only, cleared at session end).
    channels: Option<SharedChannels>,
    exclusion_count: usize,
    /// The packet loop's owner lookups; their counts are logged at session end.
    owners: Option<Arc<Owners>>,
}

impl Active {
    /// Replaces the whole set with already validated keys; new flows only.
    pub fn set_exclusions(&mut self, keys: Vec<ExclusionKey>) {
        if let Some(channels) = &self.channels {
            self.exclusion_count = flows::set_exclusions(channels, keys);
        }
    }

    pub fn exclusion_count(&self) -> usize {
        self.exclusion_count
    }

    /// False once the packet loop has ended (device error): the capture routes would black-hole
    /// all traffic, so the session must end.
    pub fn packet_loop_alive(&self) -> bool {
        self.packet_loop.as_ref().is_some_and(|p| !p.is_finished())
    }

    /// Signalled when IPv6 may have appeared on the host while capture is skipped.
    pub fn ipv6_changed(&self) -> Option<Arc<Notify>> {
        self.ipv6_skipped.as_ref().map(|s| Arc::clone(&s.changed))
    }
}

/// IPv6 interface/address change notifications for a session running without IPv6 capture.
struct Ipv6Skip {
    _watch: Ipv6Watch,
    changed: Arc<Notify>,
}

impl Ipv6Skip {
    fn start() -> Result<Self, ApplyError> {
        let changed = Arc::new(Notify::new());
        let watch = Ipv6Watch::start(Arc::clone(&changed)).map_err(|e| {
            tracing::warn!(error = %e, "ipv6 change watch failed");
            ApplyError::Apply("ipv6 watch")
        })?;
        // One re-check right away covers a change between the start-time probes and registration.
        changed.notify_one();
        Ok(Self {
            _watch: watch,
            changed,
        })
    }
}

/// TUN + flags + routes for `specs` (already structurally valid). On failure everything done so
/// far is restored before returning.
pub async fn start(ctx: &Ctx, specs: &[ChannelSpec]) -> Result<Active, ApplyError> {
    let mut active = Active::default();
    match block_in_place(|| stage(ctx, specs, &mut active)) {
        Ok(()) => Ok(active),
        Err(err) => {
            finish(ctx, active).await;
            Err(err)
        }
    }
}

fn stage(ctx: &Ctx, specs: &[ChannelSpec], st: &mut Active) -> Result<(), ApplyError> {
    let egress = check_live(specs)?;
    flows::reset(&ctx.channels);
    flows::set_channels(&ctx.channels, specs, &egress);
    let journal = st
        .journal
        .insert(Journal::begin(ctx.dir).map_err(journal_err)?);
    let tun = Tun::create(&ctx.own_dir).map_err(|e| {
        tracing::warn!(error = %e, "adapter setup failed");
        ApplyError::Driver
    })?;
    journal.record_tun(tun.luid()).map_err(journal_err)?;
    let tun = st.tun.insert(tun);
    turn_off_flags(journal, specs)?;
    let channels = Arc::clone(&ctx.channels);
    st.channels = Some(Arc::clone(&channels));
    let owners = Owners::new();
    st.owners = Some(Arc::clone(&owners));
    st.packet_loop = Some(flows::spawn(
        tun.io(),
        channels,
        owners,
        Arc::clone(&ctx.flows),
    ));
    // IPv4 routes → ULA → IPv6 routes (D27). Any failure fails `start` with `apply_failed` and the
    // caller rolls everything back: IPv4 is never captured while IPv6 silently is not.
    add_routes(journal, tun.luid(), &IPV4_CAPTURE)?;
    capture_ipv6(journal, tun, &mut st.ipv6_skipped)
}

/// ULA → IPv6 routes, or a skip that keeps (or starts) the change watch in `skipped`. Used at
/// start and when IPv6 appears mid-session; an `Err` ends the session with `apply_failed`.
fn capture_ipv6(
    journal: &mut Journal,
    tun: &Tun,
    skipped: &mut Option<Ipv6Skip>,
) -> Result<(), ApplyError> {
    // The ULA needs no journal entry of its own: it is fixed and lives on the journaled TUN.
    let ula = tun
        .add_ula()
        .map_or_else(|e| ula_failure(tun.luid(), &e), |()| UlaOutcome::Added);
    if ula != UlaOutcome::Ipv6Unavailable {
        *skipped = None;
        return match ipv6_plan(ula, true) {
            Ipv6Plan::Capture => add_routes(journal, tun.luid(), &IPV6_CAPTURE),
            Ipv6Plan::Skip | Ipv6Plan::Fail => Err(ApplyError::Apply("ipv6 address")),
        };
    }
    // Watch before probing the host, so IPv6 appearing in between is not missed.
    let watch = match skipped.take() {
        Some(watch) => watch,
        None => Ipv6Skip::start()?,
    };
    if ipv6_plan(ula, host_ipv6(tun.luid())) != Ipv6Plan::Skip {
        return Err(ApplyError::Apply("ipv6 address"));
    }
    // Nothing IPv6 is journaled, so restore has no IPv6 step to undo.
    tracing::info!("ipv6 capture skipped: no ipv6 on host");
    *skipped = Some(watch);
    Ok(())
}

/// While IPv6 capture is skipped, on every `update` and change notification: IPv6 that has
/// appeared (TUN or any other adapter) starts capture now, or ends the session if that fails.
pub fn recheck_ipv6(active: &mut Active) -> Result<(), ApplyError> {
    let Active {
        journal: Some(journal),
        tun: Some(tun),
        ipv6_skipped,
        ..
    } = active
    else {
        return Ok(());
    };
    block_in_place(|| {
        let luid = tun.luid();
        let tun_ipv6 = routes::tun_has_ipv6(luid)
            .inspect_err(|e| tracing::warn!(error = %e, "TUN IPv6 check failed"))
            .ok();
        if !capture_required(ipv6_skipped.is_some(), tun_ipv6, host_ipv6(luid)) {
            return Ok(());
        }
        tracing::warn!("ipv6 appeared during the session; starting ipv6 capture");
        capture_ipv6(journal, tun, ipv6_skipped)
    })
}

/// Classifies a failed ULA add; only a TUN without an IPv6 interface may lead to a skip.
fn ula_failure(tun: u64, err: &std::io::Error) -> UlaOutcome {
    tracing::warn!(error = %err, "TUN IPv6 address failed");
    match routes::tun_has_ipv6(tun) {
        Ok(false) => UlaOutcome::Ipv6Unavailable,
        _ => UlaOutcome::Failed,
    }
}

/// Whether another adapter has IPv6; an unreadable state counts as yes (fail-closed).
fn host_ipv6(tun: u64) -> bool {
    routes::host_has_ipv6(tun).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "host IPv6 check failed");
        ipv6::host_has_ipv6(tun, None)
    })
}

fn add_routes(
    journal: &mut Journal,
    tun: u64,
    prefixes: &[CapturePrefix],
) -> Result<(), ApplyError> {
    journal.record_routes(prefixes).map_err(journal_err)?;
    for prefix in prefixes {
        routes::add_capture(tun, *prefix).map_err(|e| {
            tracing::warn!(error = %e, ?prefix, "capture route failed");
            ApplyError::Apply("route")
        })?;
    }
    Ok(())
}

/// New channel set for a running session: re-checked live (fresh exits); a structural change also turns
/// off flags of new channels. Nothing is applied (no gate, no `closeFlows`) unless every check passed.
pub fn update(ctx: &Ctx, active: &mut Active, specs: &[ChannelSpec]) -> Result<(), ApplyError> {
    block_in_place(|| {
        let egress = check_live(specs)?;
        let journal = active
            .journal
            .as_mut()
            .ok_or(ApplyError::Apply("no session"))?;
        let previous = flows::current_specs(&ctx.channels);
        if classify_update(&previous, specs) == UpdateKind::Structural {
            turn_off_flags(journal, specs)?;
        }
        flows::set_channels(&ctx.channels, specs, &egress);
        Ok(())
    })
}

/// Stops the packet loop, restores everything the journal records, removes the adapter and,
/// if every step worked, the snapshot. `true` when the network is fully restored.
pub async fn finish(ctx: &Ctx, active: Active) -> bool {
    if let Some(packet_loop) = &active.packet_loop {
        packet_loop.abort();
    }
    if let Some(owners) = &active.owners {
        owners.flush_stats();
    }
    // Neither the excluded set (helper-pipe.md §Exclusions) nor `channelBytes` outlive the session.
    flows::reset(&ctx.channels);
    let ok = active
        .journal
        .as_ref()
        .is_none_or(|j| block_in_place(|| restore::undo(j.snapshot())));
    if let Some(tun) = active.tun {
        tun.close().await;
    }
    let journaled = active.journal.is_some();
    ok && (!journaled || block_in_place(|| ctx.dir.delete_snapshot().is_ok()))
}

fn journal_err(e: winnet::statedir::StateDirError) -> ApplyError {
    tracing::warn!(error = %e, "snapshot write failed");
    ApplyError::Apply("snapshot")
}

/// Each spec must be a present physical adapter (never the TUN, loopback, VPN or virtual) with the
/// same IPv4 interface index. Returns each channel's exit.
fn check_live(specs: &[ChannelSpec]) -> Result<HashMap<u32, Egress>, ApplyError> {
    let live = adapters::list().map_err(|_| ApplyError::Apply("adapter list"))?;
    let mut egress = HashMap::new();
    for spec in specs {
        let found = live
            .iter()
            .find(|a| a.luid == spec.luid && a.if_index == spec.if_index && a.kind.is_some())
            .ok_or(ApplyError::Invalid("not a present physical adapter"))?;
        let exit = Egress {
            if_index: spec.if_index,
            source: found.ipv4,
        };
        egress.insert(spec.if_index, exit);
    }
    Ok(egress)
}

/// Turns weakHostSend/forwarding off (IPv4) on channel adapters that have them on, recording
/// the originals first. Adapters already recorded this session are left as they are.
fn turn_off_flags(journal: &mut Journal, specs: &[ChannelSpec]) -> Result<(), ApplyError> {
    for spec in specs {
        if journal.has_if_setting(spec.luid) {
            continue;
        }
        let now = ifsettings::current(spec.luid, IpFamily::Ipv4)
            .map_err(|_| ApplyError::Apply("read flags"))?;
        if !now.weak_host_send && !now.forwarding {
            continue;
        }
        journal.record_if_setting(now).map_err(journal_err)?;
        ifsettings::turn_off(spec.luid, IpFamily::Ipv4).map_err(|e| {
            tracing::warn!(error = %e, "turning off weak host send failed");
            ApplyError::Apply("flags")
        })?;
    }
    Ok(())
}
