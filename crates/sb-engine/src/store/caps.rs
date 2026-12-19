//! `caps.json`: cap counters per adapter GUID (the setting itself lives in channels.json).

use std::collections::BTreeMap;

use sb_core::api::ChannelId;
use sb_core::caps::Counter;
use sb_core::channel::is_channel_id;
use sb_core::schedule::{format_date, parse_date};
use serde::{Deserialize, Serialize};

use super::{MAX_RECORDS, STORE_VERSION, StoreFile};

/// One channel's counter; dates are local calendar dates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapRecord {
    pub used_bytes: u64,
    pub period_start: String,
    #[serde(default)]
    pub warned_period: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapsFile {
    pub version: u32,
    pub channels: BTreeMap<ChannelId, CapRecord>,
}

impl Default for CapsFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            channels: BTreeMap::new(),
        }
    }
}

impl CapRecord {
    pub fn from_counter(c: &Counter) -> Self {
        Self {
            used_bytes: c.used,
            period_start: format_date(c.period_start),
            warned_period: c.warned_period.map(format_date),
        }
    }

    /// `None` when a date is not a real one (the whole file is then corrupt).
    pub fn to_counter(&self) -> Option<Counter> {
        let warned_period = match &self.warned_period {
            Some(text) => Some(parse_date(text)?),
            None => None,
        };
        Some(Counter {
            used: self.used_bytes,
            period_start: parse_date(&self.period_start)?,
            warned_period,
        })
    }
}

impl StoreFile for CapsFile {
    fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
            && self.channels.len() <= MAX_RECORDS
            && self
                .channels
                .iter()
                .all(|(id, rec)| is_channel_id(id) && rec.to_counter().is_some())
    }
}

#[cfg(test)]
mod tests {
    use sb_core::schedule::LocalDate;

    use super::*;

    #[test]
    fn dates_round_trip_and_bad_ones_are_rejected() {
        let d = LocalDate {
            year: 2028,
            month: 2,
            day: 29,
        };
        assert_eq!(parse_date(&format_date(d)), Some(d));
        for bad in ["2027-02-29", "2026-13-01", "2026-1-01", "2026-01-00", "x"] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
