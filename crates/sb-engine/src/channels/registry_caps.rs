//! Data caps on the registry (L04, D32): the stored setting, the fail-closed capped set and the
//! wire form of `Channel.cap`.

use std::collections::BTreeMap;

use sb_core::api::{ChannelId, DataCap};
use sb_core::caps::MAX_UI_BYTES;

use super::registry::Registry;
use crate::caps::CapUsage;
use crate::store::{CapPref, ChannelsFile};

/// The stored cap setting of `id`; no prefs entry reads as `Off`.
pub(crate) fn cap_of(prefs: &ChannelsFile, id: &str) -> CapPref {
    prefs.channels.get(id).map_or(CapPref::Off, |p| p.cap)
}

impl Registry {
    /// The stored cap setting of a known channel.
    pub fn cap_pref(&self, id: &str) -> Option<CapPref> {
        self.entries.get(id)?;
        Some(cap_of(&self.prefs, id))
    }

    /// Stores the cap setting of a known channel; `None` for an unknown one. Usage follows from the
    /// caps task (`set_cap_usage`).
    pub fn set_cap(&mut self, id: &str, cap: CapPref) -> Option<()> {
        self.entries.get(id)?;
        self.prefs.channels.get_mut(id)?.cap = cap;
        self.refresh();
        Some(())
    }

    /// The channel is capped now (reached, `Invalid` or not yet counted).
    pub fn is_capped(&self, id: &str) -> bool {
        self.caps.is_capped(id)
    }

    /// Cap usage as last published.
    pub fn cap_usage(&self) -> &BTreeMap<ChannelId, CapUsage> {
        &self.usage
    }

    /// Publishes cap usage (at most every 5 s while counting, at once on an edge).
    pub fn set_cap_usage(&mut self, usage: BTreeMap<ChannelId, CapUsage>) {
        self.usage = usage;
        self.refresh();
    }

    /// M1: adapters with a caps.json counter after channels.json was lost; a cap reading `Off`
    /// becomes `Invalid` (reached until "Reset now").
    pub fn mark_lost_caps(&mut self, ids: impl IntoIterator<Item = ChannelId>) {
        for id in ids {
            match self.prefs.channels.get_mut(&id) {
                Some(prefs) if prefs.cap == CapPref::Off => prefs.cap = CapPref::Invalid,
                Some(_) => {}
                None => {
                    self.lost_caps.insert(id);
                }
            }
        }
        self.refresh();
    }

    /// Fail closed: `Invalid`, and a set cap without a published counter, count as capped. Also the
    /// one place `Channel.cap` / `capInvalid` are built (D32).
    pub(super) fn refresh_caps(&mut self) {
        let prefs = &self.prefs.channels;
        let usage = &self.usage;
        self.caps = prefs
            .iter()
            .filter(|(id, p)| match p.cap {
                CapPref::Off => false,
                CapPref::Invalid => true,
                CapPref::Set(_) => usage.get(*id).is_none_or(|u| u.reached),
            })
            .map(|(id, _)| id.clone())
            .collect();
        for entry in self.entries.values_mut() {
            let id = &entry.channel.id;
            let pref = cap_of(&self.prefs, id);
            (entry.channel.cap, entry.channel.cap_invalid) = cap_wire(pref, usage.get(id));
        }
    }
}

/// D32: `Invalid` → no amount, flag set; `Set` → live usage (once counted); `Off` → nothing.
fn cap_wire(pref: CapPref, usage: Option<&CapUsage>) -> (Option<DataCap>, bool) {
    match (pref, usage) {
        (CapPref::Invalid, _) => (None, true),
        (CapPref::Set(setting), Some(u)) => {
            let cap = DataCap {
                cap_bytes: setting.cap_bytes,
                reset_day: setting.reset_day,
                used_bytes: u.used.min(MAX_UI_BYTES),
                period_start_at: u.period_start_at,
                resets_at: u.resets_at,
                reached: u.reached,
            };
            (Some(cap), false)
        }
        _ => (None, false),
    }
}
