//! Settings defaults and range checks (the DTO itself lives in `api`).

pub mod endpoints;

use std::ops::RangeInclusive;

use crate::api::{
    AppError, Balancing, Categories, CategoryId, CategoryItems, CategorySettings, Language,
    Schedule, SessionMode, SpeedLimit, Theme,
};
pub use crate::api::{Settings, SettingsUpdateReq};
use crate::category::builtin;
use crate::input::check_save_dir;

pub const MAX_ACTIVE_DOWNLOADS: RangeInclusive<u8> = 1..=10;
pub const DEFAULT_MAX_ACTIVE_DOWNLOADS: u8 = 3;
/// Connections one HTTP download opens on each channel: start value and upper limit (FR-072).
pub const CONNECTIONS_PER_CHANNEL: RangeInclusive<u8> = 1..=16;
pub const DEFAULT_CONNECTIONS_PER_CHANNEL: u8 = 8;
/// 01:00 and 07:00 local time (tauri-ipc.ts `Schedule` defaults).
pub const DEFAULT_SCHEDULE_START_MIN: u16 = 60;
pub const DEFAULT_SCHEDULE_STOP_MIN: u16 = 7 * 60;
const ALL_WEEKDAYS: [u8; 7] = [0, 1, 2, 3, 4, 5, 6];
/// Bytes/s bounds of every speed limit: global, per channel, helper `limitBps` (0.1–10 000 MB/s).
pub const LIMIT_BPS: RangeInclusive<u64> = 100_000..=10_000_000_000;
/// 10 MB/s, off (tauri-ipc.ts `SpeedLimit` default).
pub const DEFAULT_SPEED_LIMIT_BPS: u64 = 10_000_000;

impl Default for SpeedLimit {
    fn default() -> Self {
        Self {
            enabled: false,
            bytes_per_sec: DEFAULT_SPEED_LIMIT_BPS,
        }
    }
}

/// The built-in list of `id`, no folder override.
fn default_category(id: CategoryId) -> CategorySettings {
    CategorySettings {
        extensions: builtin(id)
            .extensions
            .iter()
            .map(|e| (*e).to_owned())
            .collect(),
        folder: None,
    }
}

/// Sorting off, the built-in lists (ARCHITECTURE §16.6 table), no folder overrides.
impl Default for Categories {
    fn default() -> Self {
        Self {
            sort_by_type: false,
            items: CategoryItems {
                video: default_category(CategoryId::Video),
                audio: default_category(CategoryId::Audio),
                images: default_category(CategoryId::Images),
                documents: default_category(CategoryId::Documents),
                archives: default_category(CategoryId::Archives),
                programs: default_category(CategoryId::Programs),
                other: default_category(CategoryId::Other),
            },
        }
    }
}

/// The bound is checked even while the limit is off, so turning it on never meets a bad value.
pub fn validate_speed_limit(limit: &SpeedLimit) -> Result<(), AppError> {
    if LIMIT_BPS.contains(&limit.bytes_per_sec) {
        Ok(())
    } else {
        Err(AppError::invalid_input("speedLimit"))
    }
}

/// Off, every day, 01:00–07:00.
impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            days: ALL_WEEKDAYS.to_vec(),
            start_min: DEFAULT_SCHEDULE_START_MIN,
            stop_min: DEFAULT_SCHEDULE_STOP_MIN,
        }
    }
}

/// `download_dir` is empty and `language` is a placeholder: the engine fills both on first
/// run from the Windows Downloads folder and the OS language.
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::Uk,
            theme: Theme::Dark,
            download_dir: String::new(),
            mode: SessionMode::AppOnly,
            balancing: Balancing::Compatible,
            max_active_downloads: DEFAULT_MAX_ACTIVE_DOWNLOADS,
            connections_per_channel: DEFAULT_CONNECTIONS_PER_CHANNEL,
            spread_over_servers: false,
            auto_tune_connections: false,
            use_mirrors: false,
            torrent_incoming: false,
            keep_seeding: false,
            schedule: Schedule::default(),
            speed_limit: SpeedLimit::default(),
            categories: Categories::default(),
        }
    }
}

impl Settings {
    /// Range checks; errors name the failing field (`invalid_input`, `params.field`).
    pub fn validate(&self) -> Result<(), AppError> {
        crate::category::validate(&self.categories)?;
        self.validate_scalars()
    }

    /// Everything but `categories` (checked by `category::validate`, which also normalizes).
    fn validate_scalars(&self) -> Result<(), AppError> {
        if !MAX_ACTIVE_DOWNLOADS.contains(&self.max_active_downloads) {
            return Err(AppError::invalid_input("maxActiveDownloads"));
        }
        if !CONNECTIONS_PER_CHANNEL.contains(&self.connections_per_channel) {
            return Err(AppError::invalid_input("connectionsPerChannel"));
        }
        check_save_dir(&self.download_dir).map_err(|_| AppError::invalid_input("downloadDir"))?;
        crate::schedule::validate(&self.schedule)?;
        validate_speed_limit(&self.speed_limit)
    }

    /// The settings after `update`, validated; `self` stays unchanged on error.
    pub fn merged(&self, update: &SettingsUpdateReq) -> Result<Settings, AppError> {
        let mut next = Settings {
            language: update.language.unwrap_or(self.language),
            theme: update.theme.unwrap_or(self.theme),
            download_dir: update
                .download_dir
                .clone()
                .unwrap_or_else(|| self.download_dir.clone()),
            mode: update.mode.unwrap_or(self.mode),
            balancing: update.balancing.unwrap_or(self.balancing),
            max_active_downloads: update
                .max_active_downloads
                .unwrap_or(self.max_active_downloads),
            connections_per_channel: update
                .connections_per_channel
                .unwrap_or(self.connections_per_channel),
            spread_over_servers: update
                .spread_over_servers
                .unwrap_or(self.spread_over_servers),
            auto_tune_connections: update
                .auto_tune_connections
                .unwrap_or(self.auto_tune_connections),
            use_mirrors: update.use_mirrors.unwrap_or(self.use_mirrors),
            torrent_incoming: update.torrent_incoming.unwrap_or(self.torrent_incoming),
            keep_seeding: update.keep_seeding.unwrap_or(self.keep_seeding),
            schedule: update
                .schedule
                .clone()
                .unwrap_or_else(|| self.schedule.clone()),
            speed_limit: update.speed_limit.unwrap_or(self.speed_limit),
            categories: update
                .categories
                .clone()
                .unwrap_or_else(|| self.categories.clone()),
        };
        next.categories = crate::category::validate(&next.categories)?;
        next.validate_scalars()?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Settings {
        Settings {
            download_dir: "C:\\Users\\me\\Downloads".to_owned(),
            ..Settings::default()
        }
    }

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert_eq!(s.max_active_downloads, 3);
        assert_eq!(
            (s.theme, s.mode, s.balancing),
            (Theme::Dark, SessionMode::AppOnly, Balancing::Compatible)
        );
        assert!(!s.keep_seeding);
        assert!(valid().validate().is_ok());
    }

    #[test]
    fn merged_rejects_out_of_range_values() {
        let base = valid();
        for n in [0, 11] {
            let update = SettingsUpdateReq {
                max_active_downloads: Some(n),
                ..Default::default()
            };
            assert_eq!(
                base.merged(&update).unwrap_err(),
                AppError::invalid_input("maxActiveDownloads")
            );
        }
        let unc = SettingsUpdateReq {
            download_dir: Some("\\\\host\\s".into()),
            ..Default::default()
        };
        assert_eq!(
            base.merged(&unc).unwrap_err(),
            AppError::invalid_input("downloadDir")
        );
        let ok = SettingsUpdateReq {
            theme: Some(Theme::Light),
            ..Default::default()
        };
        assert_eq!(base.merged(&ok).unwrap().theme, Theme::Light);
    }

    #[test]
    fn connections_per_channel_defaults_when_unreadable_and_rejects_out_of_range() {
        let base = valid();
        let mut stored = serde_json::to_value(&base).unwrap();
        for bad in [Some(300.into()), Some("8".into()), None] {
            let fields = stored.as_object_mut().unwrap();
            match bad {
                Some(value) => fields.insert("connectionsPerChannel".to_owned(), value),
                None => fields.remove("connectionsPerChannel"),
            };
            let loaded: Settings = serde_json::from_value(stored.clone()).unwrap();
            assert_eq!(loaded, base);
            assert_eq!(loaded.connections_per_channel, 8);
        }
        for n in [0, 17] {
            let update = SettingsUpdateReq {
                connections_per_channel: Some(n),
                ..Default::default()
            };
            assert_eq!(
                base.merged(&update).unwrap_err(),
                AppError::invalid_input("connectionsPerChannel")
            );
        }
    }

    #[test]
    fn older_settings_load_with_the_speed_switches_off() {
        let on = SettingsUpdateReq {
            spread_over_servers: Some(true),
            auto_tune_connections: Some(true),
            use_mirrors: Some(true),
            ..Default::default()
        };
        let mut stored = serde_json::to_value(valid().merged(&on).unwrap()).unwrap();
        let fields = stored.as_object_mut().unwrap();
        for name in ["spreadOverServers", "autoTuneConnections", "useMirrors"] {
            assert_eq!(fields.remove(name), Some(true.into()));
        }
        let loaded: Settings = serde_json::from_value(stored).unwrap();
        assert_eq!(loaded, valid());
    }

    #[test]
    fn torrent_incoming_is_off_when_missing_or_unreadable() {
        let on = SettingsUpdateReq {
            torrent_incoming: Some(true),
            ..Default::default()
        };
        let switched = valid().merged(&on).unwrap();
        assert!(switched.torrent_incoming);
        let mut stored = serde_json::to_value(switched).unwrap();
        for bad in [Some("yes".into()), Some(1.into()), None] {
            let fields = stored.as_object_mut().unwrap();
            match bad {
                Some(value) => fields.insert("torrentIncoming".to_owned(), value),
                None => fields.remove("torrentIncoming"),
            };
            let loaded: Settings = serde_json::from_value(stored.clone()).unwrap();
            assert_eq!(loaded, valid());
        }
    }

    #[test]
    fn speed_limit_bounds_apply_even_when_off() {
        let base = valid();
        assert_eq!(base.speed_limit, SpeedLimit::default());
        for (enabled, bytes_per_sec) in [(false, 99_999), (true, 0), (true, 10_000_000_001)] {
            let update = SettingsUpdateReq {
                speed_limit: Some(SpeedLimit {
                    enabled,
                    bytes_per_sec,
                }),
                ..Default::default()
            };
            assert_eq!(
                base.merged(&update).unwrap_err(),
                AppError::invalid_input("speedLimit")
            );
        }
        let ok = SettingsUpdateReq {
            speed_limit: Some(SpeedLimit {
                enabled: true,
                bytes_per_sec: 100_000,
            }),
            ..Default::default()
        };
        assert!(base.merged(&ok).unwrap().speed_limit.enabled);
    }
}
