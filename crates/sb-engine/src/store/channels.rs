use std::collections::BTreeMap;

use sb_core::api::{ChannelId, ChannelRole, DataCapSetting};
use sb_core::channel::is_channel_id;
use sb_core::settings::LIMIT_BPS;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::{MAX_RECORDS, STORE_VERSION, StoreFile};

/// Colour slots 0..COLOR_SLOTS (palette in DESIGN.md).
pub const COLOR_SLOTS: u8 = 8;
/// How an unreadable cap is written back, so it stays `Invalid` across saves.
const INVALID_CAP_MARK: &str = "invalid";

/// What the user chose for one adapter, and its colour. Iteration-3 fields default for v2 files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelPrefs {
    pub selected: bool,
    pub color_index: u8,
    /// Out of `LIMIT_BPS` on load → `None`; a wrong type → `None` (one warn line each).
    #[serde(default, deserialize_with = "lenient")]
    pub limit_bps: Option<u64>,
    /// A wrong value → `Main` with one warn line, so it never quarantines the file (SEC-T049 M1).
    #[serde(default, deserialize_with = "lenient")]
    pub role: ChannelRole,
    #[serde(default)]
    pub cap: CapPref,
}

/// The stored cap setting. R43 fail-closed: a cap that is present but unreadable or out of range is
/// never dropped; it loads as `Invalid`, which counts as capped and reached until "Reset now" (T054).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CapPref {
    #[default]
    Off,
    Set(DataCapSetting),
    Invalid,
}

impl Serialize for CapPref {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Off => s.serialize_none(),
            Self::Set(cap) => cap.serialize(s),
            Self::Invalid => s.serialize_str(INVALID_CAP_MARK),
        }
    }
}

/// Lenient on purpose: a bad cap must not fail the whole file (that would drop every cap).
impl<'de> Deserialize<'de> for CapPref {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        if value.is_null() {
            return Ok(Self::Off);
        }
        let checked = serde_json::from_value::<DataCapSetting>(value)
            .ok()
            .filter(|cap| sb_core::caps::validate_setting(cap).is_ok());
        Ok(checked.map_or(Self::Invalid, Self::Set))
    }
}

/// Per-field fallback: a value of the wrong shape becomes the default, the rest of the file stays.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_else(|_| {
        tracing::warn!("channels.json: unreadable field value, default used");
        T::default()
    }))
}

/// `channels.json`: prefs per adapter GUID, kept when the adapter disappears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelsFile {
    pub version: u32,
    pub channels: BTreeMap<ChannelId, ChannelPrefs>,
}

impl Default for ChannelsFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            channels: BTreeMap::new(),
        }
    }
}

impl ChannelsFile {
    /// Lowest colour slot no known adapter uses; modulo 8 once all slots are taken.
    pub fn next_color(&self) -> u8 {
        let slots = usize::from(COLOR_SLOTS);
        (0..COLOR_SLOTS)
            .find(|slot| !self.channels.values().any(|p| p.color_index == *slot))
            .unwrap_or_else(|| u8::try_from(self.channels.len() % slots).unwrap_or(0))
    }
}

impl StoreFile for ChannelsFile {
    fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
            && self.channels.len() <= MAX_RECORDS
            && self
                .channels
                .iter()
                .all(|(id, prefs)| is_channel_id(id) && prefs.color_index < COLOR_SLOTS)
    }

    /// Bad limits fall back to "no limit"; invalid caps stay `Invalid`. Counts only, no values logged.
    fn sanitize(&mut self) {
        let mut limits = 0usize;
        for prefs in self.channels.values_mut() {
            if prefs.limit_bps.is_some_and(|bps| !LIMIT_BPS.contains(&bps)) {
                prefs.limit_bps = None;
                limits += 1;
            }
        }
        let caps = self
            .channels
            .values()
            .filter(|p| p.cap == CapPref::Invalid)
            .count();
        if limits > 0 || caps > 0 {
            tracing::warn!(
                limits,
                caps,
                "channels.json: out-of-range limits reset, invalid caps count as reached"
            );
        }
    }
}
