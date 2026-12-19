use serde::{Deserialize, Serialize};

use super::AppError;

/// Windows adapter GUID, lowercase, with braces.
pub type ChannelId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelType {
    Ethernet,
    Wifi,
    UsbPhone,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelHealth {
    Checking,
    Ok,
    NoInternet,
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    pub health: ChannelHealth,
    pub metered: bool,
    pub selected: bool,
    pub bind_failed: bool,
    pub same_router_as: Vec<ChannelId>,
    /// Stable colour slot 0..7, assigned on first sight and persisted by adapter GUID.
    pub color_index: u8,
    /// Download limit in bytes/s (`settings::LIMIT_BPS`); `None` = no limit.
    pub limit_bps: Option<u64>,
    pub role: ChannelRole,
    /// Data cap with live usage; `None` = no cap or `cap_invalid`.
    pub cap: Option<DataCap>,
    /// v3.1 (D32): the stored cap is unreadable; counts as reached, always with `cap: None`.
    pub cap_invalid: bool,
}

/// Eligibility for new work is decided by `sb_core::channel` (FR-055).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelRole {
    #[default]
    Main,
    Backup,
}

/// Cap usage of one channel (FR-057..060); bounds of the user part live in `crate::caps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataCap {
    pub cap_bytes: u64,
    /// Day of month 1..=31 the period starts on.
    pub reset_day: u8,
    pub used_bytes: u64,
    /// Local midnight that started the current period (epoch ms).
    pub period_start_at: i64,
    /// Local midnight of the next reset (epoch ms).
    pub resets_at: i64,
    pub reached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionMode {
    AppOnly,
    SystemWide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Balancing {
    Compatible,
    MaxSpeed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    Off,
    Starting,
    Active,
    Paused,
    Stopping,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    pub mode: SessionMode,
    pub balancing: Balancing,
    pub state: SessionState,
    pub active_channel_ids: Vec<ChannelId>,
    pub vpn_active: bool,
    pub error: Option<AppError>,
    /// Epoch ms of the current session start; `None` while `off`.
    pub started_at: Option<i64>,
    /// No main channel is eligible, so backups carry new work.
    pub using_backup: bool,
    /// Every selected channel is a backup, so they act as main.
    pub no_main_channel: bool,
}
