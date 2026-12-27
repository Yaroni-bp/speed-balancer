use serde::{Deserialize, Deserializer, Serialize};

use super::{Balancing, Categories, Schedule, SessionMode};
use crate::settings::DEFAULT_CONNECTIONS_PER_CHANNEL;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    Uk,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    Dark,
    Light,
}

/// Defaults and range checks live in `crate::settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub language: Language,
    pub theme: Theme,
    pub download_dir: String,
    pub mode: SessionMode,
    pub balancing: Balancing,
    pub max_active_downloads: u8,
    /// Lenient so a missing or unreadable stored value does not cost the other settings.
    #[serde(
        default = "default_connections_per_channel",
        deserialize_with = "connections_or_default"
    )]
    pub connections_per_channel: u8,
    /// Defaults only so a v4.1 `settings.json` (no speed switches) still loads.
    #[serde(default)]
    pub spread_over_servers: bool,
    #[serde(default)]
    pub auto_tune_connections: bool,
    #[serde(default)]
    pub use_mirrors: bool,
    /// Lenient so a missing or unreadable stored value is just "off" (S6-10).
    #[serde(default, deserialize_with = "bool_or_off")]
    pub torrent_incoming: bool,
    pub keep_seeding: bool,
    /// Default only so a v1 `settings.json` (no schedule) still loads.
    #[serde(default)]
    pub schedule: Schedule,
    /// Default only so a v2 `settings.json` (no speed limit) still loads.
    #[serde(default)]
    pub speed_limit: SpeedLimit,
    /// Default only so a v3 `settings.json` (no categories) still loads.
    #[serde(default)]
    pub categories: Categories,
}

fn default_connections_per_channel() -> u8 {
    DEFAULT_CONNECTIONS_PER_CHANNEL
}

fn connections_or_default<'de, D: Deserializer<'de>>(value: D) -> Result<u8, D::Error> {
    let stored = serde_json::Value::deserialize(value)?;
    Ok(stored
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .unwrap_or(DEFAULT_CONNECTIONS_PER_CHANNEL))
}

fn bool_or_off<'de, D: Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    let stored = serde_json::Value::deserialize(value)?;
    Ok(stored.as_bool().unwrap_or(false))
}

/// Global limit on the app's own downloads (FR-053); default and bounds live in `crate::settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedLimit {
    pub enabled: bool,
    pub bytes_per_sec: u64,
}

/// `Partial<Settings>`: only the fields present are changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsUpdateReq {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<SessionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balancing: Option<Balancing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_active_downloads: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections_per_channel: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread_over_servers: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_tune_connections: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_mirrors: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent_incoming: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_seeding: Option<bool>,
    /// Replaces the whole schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// Replaces the whole speed limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_limit: Option<SpeedLimit>,
    /// Replaces the whole categories value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Categories>,
}
