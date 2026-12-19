use serde::{Deserialize, Serialize};

use super::{Balancing, Categories, Schedule, SessionMode};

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
