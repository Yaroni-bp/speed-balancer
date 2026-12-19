//! Known channels and their state; pure data, no I/O (the engine persists and emits).

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use sb_core::api::{Channel, ChannelHealth, ChannelId, ChannelRole, ChannelType};
use sb_core::channel::{
    CapState, ChannelView, Eligibility, classify, eligible, is_vpn, same_router,
};

use crate::caps::CapUsage;
use crate::platform::Adapter;
use crate::store::{CapPref, ChannelPrefs, ChannelsFile};

/// One channel plus what the session needs to build helper specs.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelEntry {
    pub channel: Channel,
    pub luid: u64,
    pub if_index: u32,
    pub public_ip: Option<IpAddr>,
}

/// An adapter seen by a scan, already classified.
#[derive(Debug, Clone)]
pub struct AdapterView {
    pub adapter: Adapter,
    pub kind: Option<ChannelType>,
    pub metered: bool,
}

impl AdapterView {
    pub fn new(adapter: Adapter, metered: bool) -> Self {
        let kind = classify(&adapter.info);
        Self {
            adapter,
            kind,
            metered,
        }
    }
}

/// Outcome of one health probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthOutcome {
    Ok(Option<IpAddr>),
    NoInternet,
    BindFailed,
}

/// Which channels a scan brought up or took down (the channels.json writer sees pref changes itself).
#[derive(Debug, Default)]
pub struct ScanDiff {
    pub appeared: Vec<ChannelId>,
    pub vanished: Vec<ChannelId>,
}

#[derive(Debug, Default)]
pub struct Registry {
    pub(super) entries: BTreeMap<ChannelId, ChannelEntry>,
    pub(super) prefs: ChannelsFile,
    vpn_active: bool,
    /// Capped channels (reached, `Invalid`, or a cap whose counter is not known yet).
    pub(super) caps: CapState,
    /// Cap usage as last published by the caps task (L04).
    pub(super) usage: BTreeMap<ChannelId, CapUsage>,
    /// SEC-T049 M1: adapters whose cap was lost with channels.json; their first-sight cap is `Invalid`.
    pub(super) lost_caps: BTreeSet<ChannelId>,
    /// Recomputed on every change that can move it; the one source every consumer reads.
    eligibility: Eligibility,
}

impl Registry {
    pub fn new(prefs: ChannelsFile) -> Self {
        Self {
            prefs,
            ..Self::default()
        }
    }

    pub fn list(&self) -> Vec<Channel> {
        self.entries.values().map(|e| e.channel.clone()).collect()
    }

    pub fn entries(&self) -> impl Iterator<Item = &ChannelEntry> {
        self.entries.values()
    }

    pub fn prefs(&self) -> &ChannelsFile {
        &self.prefs
    }

    pub fn vpn_active(&self) -> bool {
        self.vpn_active
    }

    /// The latest main/backup decision (FR-055).
    pub fn eligibility(&self) -> &Eligibility {
        &self.eligibility
    }

    /// Selected channels whose adapter is present now.
    pub fn selected_present(&self) -> Vec<ChannelId> {
        self.entries
            .values()
            .filter(|e| e.channel.selected && e.channel.health != ChannelHealth::Disconnected)
            .map(|e| e.channel.id.clone())
            .collect()
    }

    /// Applies one adapter scan: new and returning channels start `checking`, missing ones go `disconnected`.
    pub fn apply_scan(&mut self, views: Vec<AdapterView>) -> ScanDiff {
        let mut diff = ScanDiff::default();
        self.vpn_active = views
            .iter()
            .any(|v| v.adapter.up && is_vpn(&v.adapter.info));
        let present: Vec<AdapterView> = views
            .into_iter()
            .filter(|v| v.adapter.up && v.kind.is_some())
            .collect();
        for view in &present {
            if self.upsert(view) {
                diff.appeared.push(view.adapter.id.clone());
            }
        }
        for entry in self.entries.values_mut() {
            let gone = !present.iter().any(|v| v.adapter.id == entry.channel.id);
            if gone && entry.channel.health != ChannelHealth::Disconnected {
                entry.channel.health = ChannelHealth::Disconnected;
                entry.public_ip = None;
                diff.vanished.push(entry.channel.id.clone());
            }
        }
        self.refresh();
        diff
    }

    /// Inserts or refreshes one present adapter; `true` when it (re)appeared.
    fn upsert(&mut self, view: &AdapterView) -> bool {
        let prefs = self.prefs_for(&view.adapter.id, view.metered);
        let a = &view.adapter;
        let appeared = self
            .entries
            .get(&a.id)
            .is_none_or(|e| e.channel.health == ChannelHealth::Disconnected);
        let entry = self
            .entries
            .entry(a.id.clone())
            .or_insert_with(|| ChannelEntry {
                channel: new_channel(a, prefs),
                luid: a.luid,
                if_index: a.if_index,
                public_ip: None,
            });
        let ch = &mut entry.channel;
        ch.name.clone_from(&a.info.friendly_name);
        ch.kind = view.kind.unwrap_or(ChannelType::Other);
        ch.ipv4 = a.ipv4.map(|ip| ip.to_string());
        ch.ipv6 = a.ipv6.map(|ip| ip.to_string());
        ch.metered = view.metered;
        if ch.health == ChannelHealth::Disconnected {
            ch.health = ChannelHealth::Checking;
        }
        entry.luid = a.luid;
        entry.if_index = a.if_index;
        appeared
    }

    /// Saved prefs, or first-sight prefs (metered → unselected, lowest free colour).
    fn prefs_for(&mut self, id: &ChannelId, metered: bool) -> ChannelPrefs {
        if let Some(prefs) = self.prefs.channels.get(id) {
            return *prefs;
        }
        let cap = if self.lost_caps.remove(id) {
            CapPref::Invalid
        } else {
            CapPref::Off
        };
        let prefs = ChannelPrefs {
            selected: !metered,
            color_index: self.prefs.next_color(),
            cap,
            ..ChannelPrefs::default()
        };
        self.prefs.channels.insert(id.clone(), prefs);
        prefs
    }

    /// Sets the user's choice; `None` for an unknown channel.
    pub fn select(&mut self, id: &str, selected: bool) -> Option<Channel> {
        self.edit(id, true, |ch, prefs| {
            ch.selected = selected;
            if let Some(p) = prefs {
                p.selected = selected;
            }
        })
    }

    /// Sets the channel's main/backup role (L05); `None` for an unknown channel.
    pub fn set_role(&mut self, id: &str, role: ChannelRole) -> Option<Channel> {
        self.edit(id, true, |ch, prefs| {
            ch.role = role;
            if let Some(p) = prefs {
                p.role = role;
            }
        })
    }

    /// Sets the channel's download limit (L03); `None` for an unknown channel. A limit moves
    /// nothing derived, so no refresh.
    pub fn set_limit(&mut self, id: &str, limit_bps: Option<u64>) -> Option<Channel> {
        self.edit(id, false, |ch, prefs| {
            ch.limit_bps = limit_bps;
            if let Some(p) = prefs {
                p.limit_bps = limit_bps;
            }
        })
    }

    /// One user edit of a known channel and its saved prefs, then (when `refresh`) the derived
    /// state; returns the channel as it is now.
    fn edit(
        &mut self,
        id: &str,
        refresh: bool,
        f: impl FnOnce(&mut Channel, Option<&mut ChannelPrefs>),
    ) -> Option<Channel> {
        let entry = self.entries.get_mut(id)?;
        f(&mut entry.channel, self.prefs.channels.get_mut(id));
        if refresh {
            self.refresh();
        }
        self.entries.get(id).map(|e| e.channel.clone())
    }

    /// Records a probe result; ignored for channels that went away meanwhile.
    pub fn apply_health(&mut self, id: &str, outcome: HealthOutcome) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        if entry.channel.health == ChannelHealth::Disconnected {
            return;
        }
        let (health, ip, bind_failed) = match outcome {
            HealthOutcome::Ok(ip) => (ChannelHealth::Ok, ip, false),
            HealthOutcome::NoInternet => (ChannelHealth::NoInternet, None, false),
            HealthOutcome::BindFailed => (ChannelHealth::NoInternet, None, true),
        };
        entry.channel.health = health;
        entry.channel.bind_failed = bind_failed;
        entry.public_ip = ip;
        self.refresh();
    }

    /// Everything derived from the channel states: same router groups, caps, then eligibility.
    pub(super) fn refresh(&mut self) {
        self.refresh_same_router();
        self.refresh_caps();
        let views: Vec<ChannelView<'_>> = self
            .entries
            .values()
            .map(|e| ChannelView::from(&e.channel))
            .collect();
        self.eligibility = eligible(&views, &self.caps);
    }

    /// FR-005 among selected healthy channels with a known public IP.
    fn refresh_same_router(&mut self) {
        let ips: Vec<(ChannelId, IpAddr)> = self
            .entries
            .values()
            .filter(|e| e.channel.selected && e.channel.health == ChannelHealth::Ok)
            .filter_map(|e| e.public_ip.map(|ip| (e.channel.id.clone(), ip)))
            .collect();
        let groups = same_router(&ips);
        for entry in self.entries.values_mut() {
            entry.channel.same_router_as =
                groups.get(&entry.channel.id).cloned().unwrap_or_default();
        }
    }
}

fn new_channel(a: &Adapter, prefs: ChannelPrefs) -> Channel {
    Channel {
        id: a.id.clone(),
        name: String::new(),
        kind: ChannelType::Other,
        ipv4: None,
        ipv6: None,
        health: ChannelHealth::Checking,
        metered: false,
        selected: prefs.selected,
        bind_failed: false,
        same_router_as: Vec::new(),
        color_index: prefs.color_index,
        limit_bps: prefs.limit_bps,
        role: prefs.role,
        cap: None,
        cap_invalid: false,
    }
}
