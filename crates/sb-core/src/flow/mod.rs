//! System-wide flow assigner (FR-018/FR-019): picks a channel for every new flow the helper sees.
//! Compatible = one remote IP stays on one channel (10 min, refreshed on use); Max speed = per-flow weighted spread.

mod excluded;
mod update;
pub mod weights;

#[cfg(test)]
mod excluded_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod update_tests;

pub use excluded::MAX_EXCLUDED_STICKY;
pub use update::{UpdateKind, classify_update, closing_luids};

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::api::Balancing;
use crate::exclusions::ExclusionKey;
use crate::ipc::{ChannelSpec, HelperState};

/// Interface index of the chosen channel (what `IP_UNICAST_IF` needs).
pub type ChannelIdx = u32;

/// A remote IP keeps its channel this long after its last new flow (Compatible).
pub const STICKY_TTL: Duration = Duration::from_secs(10 * 60);
/// Upper bound of remembered remote IPs; the helper sees all system traffic.
pub const MAX_STICKY: usize = 65_536;
/// While the table is full, expired entries are swept at most this often (not on every new flow).
pub const FULL_PRUNE_INTERVAL: Duration = Duration::from_secs(10);
const DNS_PORT: u16 = 53;

struct Slot {
    spec: ChannelSpec,
    /// Smooth weighted round-robin state.
    current: i64,
}

struct Sticky {
    luid: u64,
    last_used: Instant,
}

pub struct Assigner {
    balancing: Balancing,
    slots: Vec<Slot>,
    sticky: HashMap<IpAddr, Sticky>,
    last_prune: Option<Instant>,
    /// D31 keys of excluded apps (`setExclusions`), memory only.
    exclusions: HashSet<ExclusionKey>,
    /// Excluded app -> LUID of the fallback channel it keeps until that channel fails.
    excluded_sticky: HashMap<ExclusionKey, u64>,
}

impl Assigner {
    pub fn new(balancing: Balancing) -> Self {
        Self {
            balancing,
            slots: Vec::new(),
            sticky: HashMap::new(),
            last_prune: None,
            exclusions: HashSet::new(),
            excluded_sticky: HashMap::new(),
        }
    }

    /// Applies to new flows only; remembered remote IPs are kept.
    pub fn set_balancing(&mut self, balancing: Balancing) {
        self.balancing = balancing;
    }

    /// Replaces the channel set (already checked with `ipc::validate_specs`).
    pub fn set_channels(&mut self, specs: &[ChannelSpec]) {
        self.slots = specs
            .iter()
            .map(|spec| Slot {
                spec: *spec,
                current: 0,
            })
            .collect();
        self.prune_excluded();
    }

    /// Drops remembered remote IPs and excluded apps on `luid` (its flows were closed by `closeFlows`).
    pub fn forget(&mut self, luid: u64) {
        self.sticky.retain(|_, s| s.luid != luid);
        self.excluded_sticky.retain(|_, l| *l != luid);
    }

    /// `Paused` while fewer than two channels are healthy: everything goes to the healthy one.
    pub fn state(&self) -> HelperState {
        if self.healthy().count() >= 2 {
            HelperState::Active
        } else {
            HelperState::Paused
        }
    }

    /// Channel for a new flow to `remote`; `None` only when there are no channels.
    pub fn assign(&mut self, remote: SocketAddr, now: Instant) -> Option<ChannelIdx> {
        if self.slots.is_empty() {
            return None;
        }
        if self.state() == HelperState::Paused {
            return Some(self.fallback());
        }
        if remote.port() == DNS_PORT {
            return Some(self.dns_channel());
        }
        let picked = match self.balancing {
            Balancing::MaxSpeed => self.next_weighted(),
            Balancing::Compatible => self.sticky_pick(remote.ip(), now),
        };
        Some(picked)
    }

    /// Channel for a new flow of the app keyed `app` (`None` = owner unknown): an excluded app goes
    /// through [`Self::assign_excluded`], with nothing eligible (or any other app) the normal rule.
    pub fn assign_for(
        &mut self,
        remote: SocketAddr,
        app: Option<&ExclusionKey>,
        now: Instant,
    ) -> Option<ChannelIdx> {
        let excluded = app.filter(|key| self.excludes(key));
        excluded
            .and_then(|key| self.assign_excluded(key))
            .or_else(|| self.assign(remote, now))
    }

    fn healthy(&self) -> impl Iterator<Item = &ChannelSpec> {
        self.slots.iter().map(|s| &s.spec).filter(|s| s.healthy)
    }

    fn default_spec(&self) -> Option<&ChannelSpec> {
        self.slots.iter().map(|s| &s.spec).find(|s| s.is_default)
    }

    /// The one healthy channel; with none healthy, the Windows default channel so traffic still flows.
    fn fallback(&self) -> ChannelIdx {
        let first = self.slots.first().map(|s| &s.spec);
        let spec = self.healthy().next().or(self.default_spec()).or(first);
        spec.map_or(0, |s| s.if_index)
    }

    /// DNS never round-robins: the default channel while healthy, else the heaviest healthy one.
    fn dns_channel(&self) -> ChannelIdx {
        if let Some(spec) = self.default_spec().filter(|s| s.healthy) {
            return spec.if_index;
        }
        let best = self.fastest_healthy();
        best.map_or_else(|| self.fallback(), |s| s.if_index)
    }

    /// Highest weight (D28: measured in this session); ties -> first in the set.
    fn fastest_healthy(&self) -> Option<&ChannelSpec> {
        self.healthy().fold(None, |best, s| match best {
            Some(b) if b.weight >= s.weight => Some(b),
            _ => Some(s),
        })
    }

    fn next_weighted(&mut self) -> ChannelIdx {
        match self.next_weighted_spec() {
            Some(spec) => spec.if_index,
            None => self.fallback(),
        }
    }

    /// Smooth weighted round-robin over healthy channels (ties -> first in the set).
    fn next_weighted_spec(&mut self) -> Option<ChannelSpec> {
        let mut total = 0;
        for slot in self.slots.iter_mut().filter(|s| s.spec.healthy) {
            slot.current += i64::from(slot.spec.weight);
            total += i64::from(slot.spec.weight);
        }
        let best = self
            .slots
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.spec.healthy)
            .max_by_key(|(i, s)| (s.current, Reverse(*i)))
            .map(|(_, s)| s)?;
        best.current -= total;
        Some(best.spec)
    }

    fn sticky_pick(&mut self, ip: IpAddr, now: Instant) -> ChannelIdx {
        self.prune(now);
        let kept = self
            .sticky
            .get(&ip)
            .filter(|s| fresh(s, now))
            .map(|s| s.luid);
        let live = kept.and_then(|luid| self.healthy().find(|s| s.luid == luid).copied());
        let Some(spec) = live.or_else(|| self.next_weighted_spec()) else {
            return self.fallback();
        };
        if self.sticky.len() < MAX_STICKY || self.sticky.contains_key(&ip) {
            let entry = Sticky {
                luid: spec.luid,
                last_used: now,
            };
            self.sticky.insert(ip, entry);
        }
        spec.if_index
    }

    /// Drops expired IPs once per TTL, or once per [`FULL_PRUNE_INTERVAL`] while the table is full,
    /// so a full table of fresh IPs never costs a full scan per new flow (new IPs just aren't kept).
    fn prune(&mut self, now: Instant) {
        let full = self.sticky.len() >= MAX_STICKY;
        let due = self.last_prune.is_none_or(|at| {
            let since = now.duration_since(at);
            since >= STICKY_TTL || (full && since >= FULL_PRUNE_INTERVAL)
        });
        if due {
            self.sticky.retain(|_, s| fresh(s, now));
            self.last_prune = Some(now);
        }
    }
}

fn fresh(sticky: &Sticky, now: Instant) -> bool {
    now.duration_since(sticky.last_used) < STICKY_TTL
}
