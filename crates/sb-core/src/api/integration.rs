use serde::{Deserialize, Serialize};

/// UUID v4 made by the browser extension for one handoff; valid in the core for 30 minutes.
pub type HandoffId = String;

/// ISO weekday minus one: 0 = Monday … 6 = Sunday (range checked by `crate::schedule`).
pub type Weekday = u8;

/// Defaults and checks live in `crate::settings` / `crate::schedule`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub days: Vec<Weekday>,
    /// Local wall-clock minute of day 0..1439.
    pub start_min: u16,
    pub stop_min: u16,
}

/// Computed from `Settings.schedule` and the local clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduleStatus {
    /// True when the schedule is off, or now is inside a window.
    pub open: bool,
    pub next_start_at: Option<i64>,
    pub next_stop_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutostartApproval {
    Approved,
    DisabledInWindows,
}

/// `enabled` = the app's own HKCU Run value exists (the registry is the truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Autostart {
    pub enabled: bool,
    pub approval: AutostartApproval,
}

/// Absolute path of each installed extension build; `None` = the folder or its `manifest.json` is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionDirs {
    pub chromium: Option<String>,
    pub firefox: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserIntegration {
    pub last_contact_at: Option<i64>,
    pub connected: bool,
    /// Computed at startup from the exe dir, never persisted.
    pub extension_dirs: ExtensionDirs,
}

/// Browser that handed the item over, derived from the handoff's User-Agent (`handoff::source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceBrowser {
    Chrome,
    Edge,
    Firefox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandoffKind {
    Url,
    Magnet,
}

/// A download handed over by the extension, waiting for the user's dialog. Cookies never reach the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HandoffOffer {
    pub id: HandoffId,
    pub kind: HandoffKind,
    pub url: String,
    /// Browser's suggested name (unsanitized display hint).
    pub file_name: Option<String>,
    pub size_bytes: Option<u64>,
    pub received_at: i64,
    pub source_browser: Option<SourceBrowser>,
    /// Referrer host only (no scheme, port, path or query); the full referrer never leaves the engine.
    pub site_host: Option<String>,
}
