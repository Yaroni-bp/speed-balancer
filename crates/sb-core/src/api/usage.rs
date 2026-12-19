use serde::{Deserialize, Serialize};

use super::ChannelId;

/// `rename_all` cannot produce names that start with a digit, so each variant is renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatsRange {
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "12m")]
    Months12,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageChannel {
    pub id: ChannelId,
    /// Live adapter name, else the last name stored in usage.json.
    pub name: String,
    pub connected: bool,
    pub color_index: u8,
}

/// Bytes per channel; wire values are clamped to ≤ 2^53 − 1 when the DTO is built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageValue {
    pub id: ChannelId,
    pub down_bytes: u64,
    pub up_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageBucket {
    /// Local `YYYY-MM-DD` (7d, 30d) or `YYYY-MM` (12m).
    pub start: String,
    pub values: Vec<UsageValue>,
}

/// `stats_history` result; rules in ARCHITECTURE §16.5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageHistory {
    pub range: StatsRange,
    pub channels: Vec<UsageChannel>,
    /// Oldest first, always the range's length.
    pub buckets: Vec<UsageBucket>,
    pub totals: Vec<UsageValue>,
}
