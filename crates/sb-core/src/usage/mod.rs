//! Traffic statistics book (L10, ARCHITECTURE §16.5): per local date per channel `{down, up}`, prune,
//! `history`, the per-channel baseline over ledger snapshots and the `usage.json` shape.

mod date;
mod file;
mod history;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};

pub use crate::schedule::{format_date, parse_date};
pub use file::{STORE_VERSION, UsageFile, UsageRecord};
pub use history::{Live, LiveChannel};

use crate::api::ChannelId;
use crate::schedule::LocalDate;

/// Days kept, today included (today − 399 … today).
pub const RETAIN_DAYS: i64 = 400;
/// A date this far past today survives a clock set back and comes back into view later.
pub const FUTURE_DAYS: i64 = 400;
/// Channel records the book holds; a new channel beyond this is not recorded.
pub const MAX_CHANNELS: usize = 64;

/// One channel's history: the last adapter name seen and `(down, up)` per local date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelUsage {
    pub last_name: String,
    pub days: BTreeMap<LocalDate, (u64, u64)>,
}

impl ChannelUsage {
    fn has_bytes(&self) -> bool {
        self.days.values().any(|&(down, up)| down > 0 || up > 0)
    }
}

/// How an `add` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    Counted,
    /// Zero bytes: nothing to record.
    Nothing,
    /// A new channel while `MAX_CHANNELS` records exist: dropped.
    Full,
}

/// Every channel's history; sums saturate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageBook {
    pub channels: BTreeMap<ChannelId, ChannelUsage>,
}

impl UsageBook {
    /// Adds `(down, up)` on `date`; the record is created on its first non-zero add.
    pub fn add(&mut self, id: &str, date: LocalDate, (down, up): (u64, u64)) -> Added {
        if down == 0 && up == 0 {
            return Added::Nothing;
        }
        if !self.channels.contains_key(id) && self.channels.len() >= MAX_CHANNELS {
            return Added::Full;
        }
        let record = self.channels.entry(id.to_owned()).or_default();
        let day = record.days.entry(date).or_default();
        day.0 = day.0.saturating_add(down);
        day.1 = day.1.saturating_add(up);
        Added::Counted
    }

    /// Stores the adapter's current name on an existing record; `true` when it changed.
    pub fn set_name(&mut self, id: &str, name: &str) -> bool {
        match self.channels.get_mut(id) {
            Some(record) if record.last_name != name => {
                name.clone_into(&mut record.last_name);
                true
            }
            _ => false,
        }
    }

    /// Drops dates before `today − 399` and after `today + 400`, then records left with no days.
    pub fn prune(&mut self, today: LocalDate) {
        let today = today.to_days();
        let keep = (today - (RETAIN_DAYS - 1))..=(today + FUTURE_DAYS);
        for record in self.channels.values_mut() {
            record.days.retain(|date, _| keep.contains(&date.to_days()));
        }
        self.channels.retain(|_, record| !record.days.is_empty());
    }

    pub fn clear(&mut self) {
        self.channels.clear();
    }
}

/// Last ledger `(rx, tx)` per channel; the growth since then is what a sample counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Baseline {
    last: HashMap<ChannelId, (u64, u64)>,
}

impl Baseline {
    /// Starts from `now`: only growth after it counts (stats_clear).
    pub fn at(now: HashMap<ChannelId, (u64, u64)>) -> Self {
        Self { last: now }
    }

    /// Non-zero `(down, up)` growth per channel since the last call; `now` becomes the baseline.
    /// A value below the baseline counts 0 in that direction.
    pub fn advance(&mut self, now: HashMap<ChannelId, (u64, u64)>) -> Vec<(ChannelId, (u64, u64))> {
        let mut grown = Vec::new();
        for (id, (rx, tx)) in &now {
            let (prev_rx, prev_tx) = self.last.get(id).copied().unwrap_or_default();
            let delta = (rx.saturating_sub(prev_rx), tx.saturating_sub(prev_tx));
            if delta != (0, 0) {
                grown.push((id.clone(), delta));
            }
        }
        self.last = now;
        grown
    }
}
