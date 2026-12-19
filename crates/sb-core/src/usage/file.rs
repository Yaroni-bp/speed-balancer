//! `usage.json` shape and its per-field checks (ARCHITECTURE §16.5); the engine store writes it atomically.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{ChannelUsage, MAX_CHANNELS, UsageBook};
use crate::api::ChannelId;
use crate::channel::is_channel_id;
use crate::schedule::{format_date, parse_date};

/// Version of every store file; lives here because sb-core cannot see the engine, which re-exports
/// it as `store::STORE_VERSION`.
pub const STORE_VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 256;
/// 400 kept days plus up to 400 future ones (clock set back) plus today.
const MAX_DAYS: usize = 801;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageRecord {
    pub last_name: String,
    /// `YYYY-MM-DD` → `[down, up]`.
    pub days: BTreeMap<String, (u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageFile {
    pub version: u32,
    pub channels: BTreeMap<ChannelId, UsageRecord>,
}

impl UsageRecord {
    fn is_valid(&self) -> bool {
        self.last_name.chars().count() <= MAX_NAME_CHARS
            && self.days.len() <= MAX_DAYS
            && self.days.keys().all(|key| parse_date(key).is_some())
    }
}

impl UsageFile {
    /// Version, record count, GUID text, name length, day count and real dates; any miss = corrupt.
    pub fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
            && self.channels.len() <= MAX_CHANNELS
            && self
                .channels
                .iter()
                .all(|(id, rec)| is_channel_id(id) && rec.is_valid())
    }

    pub fn from_book(book: &UsageBook) -> Self {
        let channels = book
            .channels
            .iter()
            .map(|(id, usage)| {
                let days = usage
                    .days
                    .iter()
                    .map(|(date, bytes)| (format_date(*date), *bytes))
                    .collect();
                let record = UsageRecord {
                    last_name: usage.last_name.clone(),
                    days,
                };
                (id.clone(), record)
            })
            .collect();
        Self {
            version: STORE_VERSION,
            channels,
        }
    }

    /// Call after `is_valid` (a key that is not a date is skipped, never guessed).
    pub fn into_book(self) -> UsageBook {
        let channels = self
            .channels
            .into_iter()
            .map(|(id, rec)| {
                let days = rec
                    .days
                    .iter()
                    .filter_map(|(key, bytes)| Some((parse_date(key)?, *bytes)))
                    .collect();
                let usage = ChannelUsage {
                    last_name: rec.last_name,
                    days,
                };
                (id, usage)
            })
            .collect();
        UsageBook { channels }
    }
}
