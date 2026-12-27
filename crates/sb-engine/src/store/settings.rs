use std::ops::RangeInclusive;

use sb_core::api::{Categories, Settings, SpeedLimit};
use sb_core::category::{self, BUILTIN, id_str, item, item_mut};
use sb_core::input::check_save_dir;
use sb_core::schedule;
use sb_core::settings::{
    CONNECTIONS_PER_CHANNEL, DEFAULT_CONNECTIONS_PER_CHANNEL, MAX_ACTIVE_DOWNLOADS,
    validate_speed_limit,
};
use serde::{Deserialize, Deserializer, Serialize};

use super::{STORE_VERSION, StoreFile};

/// `settings.json`: the contract `Settings` plus whether the session was on at quit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsFile {
    pub version: u32,
    pub settings: Settings,
    /// First run counts as active: App-only multi-channel is the default (D14).
    pub session_was_active: bool,
    /// Last valid message from the browser's native host (epoch ms; FR-050), saved ≤ once a minute.
    #[serde(default)]
    pub last_contact_at: Option<i64>,
    /// Port for incoming torrent peers once chosen; kept for good, the user may have forwarded it.
    #[serde(default, deserialize_with = "port_or_none")]
    pub torrent_port: Option<u16>,
}

/// An unreadable or out-of-range port only means a new one is chosen; it never costs the file.
fn port_or_none<'de, D: Deserializer<'de>>(value: D) -> Result<Option<u16>, D::Error> {
    let stored = serde_json::Value::deserialize(value)?;
    Ok(stored
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|port| SettingsFile::TORRENT_PORTS.contains(port)))
}

impl SettingsFile {
    /// Port of the incoming-peer listeners: below the Windows dynamic range (§18.9).
    pub const TORRENT_PORTS: RangeInclusive<u16> = 20_000..=44_999;

    pub fn new(settings: Settings) -> Self {
        Self {
            version: STORE_VERSION,
            settings,
            session_was_active: true,
            last_contact_at: None,
            torrent_port: None,
        }
    }
}

impl StoreFile for SettingsFile {
    /// Range checks only: an empty or vanished download dir is fixed by the user, not a corrupt file.
    fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
            && MAX_ACTIVE_DOWNLOADS.contains(&self.settings.max_active_downloads)
            && schedule::validate(&self.settings.schedule).is_ok()
    }

    /// An out-of-range speed limit (→ off, 10 MB/s) or connections per channel (→ 8) falls back to
    /// its default; the value is not logged.
    fn sanitize(&mut self) {
        if validate_speed_limit(&self.settings.speed_limit).is_err() {
            self.settings.speed_limit = SpeedLimit::default();
            tracing::warn!("settings.json: out-of-range speed limit reset to default");
        }
        if !CONNECTIONS_PER_CHANNEL.contains(&self.settings.connections_per_channel) {
            self.settings.connections_per_channel = DEFAULT_CONNECTIONS_PER_CHANNEL;
            tracing::warn!("settings.json: out-of-range connections per channel reset to default");
        }
        sanitize_categories(&mut self.settings.categories);
    }
}

/// A stored value is never trusted (ARCHITECTURE §16.6): a bad `folder` → null; lists that fail
/// `validate` → the table defaults, folders and `sortByType` kept. Logs carry category ids only.
fn sanitize_categories(categories: &mut Categories) {
    for id in BUILTIN.iter().map(|b| b.id) {
        let folder = &mut item_mut(&mut categories.items, id).folder;
        if folder
            .as_deref()
            .is_some_and(|f| check_save_dir(f).is_err())
        {
            *folder = None;
            tracing::warn!(
                category = id_str(id),
                "settings.json: invalid category folder reset"
            );
        }
    }
    match category::validate(categories) {
        Ok(normalized) => *categories = normalized,
        Err(_) => {
            let mut lists = Categories {
                sort_by_type: categories.sort_by_type,
                ..Categories::default()
            };
            for id in BUILTIN.iter().map(|b| b.id) {
                item_mut(&mut lists.items, id).folder = item(&categories.items, id).folder.clone();
            }
            *categories = lists;
            tracing::warn!("settings.json: invalid category lists reset to defaults");
        }
    }
}
