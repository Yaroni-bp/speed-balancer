use serde::{Deserialize, Serialize};

use super::{
    Autostart, BrowserIntegration, CategoryId, Channel, DownloadSummary, HandoffOffer,
    ScheduleStatus, Session, Settings, TorrentIncoming,
};

/// UUID v4 for a probed link or an inspected torrent; valid for 10 minutes.
pub type SourceToken = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkProbeResult {
    pub token: SourceToken,
    pub file_name: String,
    pub size_bytes: Option<u64>,
    pub range_supported: bool,
    pub category: CategoryId,
    /// Folder the dialog starts with (§16.6): `downloadDir` or the ready category folder.
    pub suggested_dir: String,
    /// The category folder was not usable; `suggested_dir` is `downloadDir`.
    pub dir_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TorrentFileEntry {
    pub index: u32,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TorrentMeta {
    pub token: SourceToken,
    pub name: String,
    pub info_hash: String,
    pub size_bytes: u64,
    pub files: Vec<TorrentFileEntry>,
    /// Category of the largest file (ties: lowest index).
    pub category: CategoryId,
    pub suggested_dir: String,
    pub dir_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TorrentSource {
    Magnet { uri: String },
    File { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AddSource {
    Http {
        token: SourceToken,
        /// 0..5 http/https links to the same file (FR-077).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mirrors: Option<Vec<String>>,
    },
    Torrent {
        token: SourceToken,
        file_indexes: Vec<u32>,
    },
}

/// Something handed to the app from outside (second launch, file association, `magnet:` link).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Incoming {
    Url { value: String },
    Magnet { value: String },
    TorrentFile { path: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "camelCase", deny_unknown_fields)]
pub enum AppNotice {
    NetworkRestoredAfterCrash,
    NetworkRestoreNeeded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bootstrap {
    pub version: String,
    pub settings: Settings,
    pub channels: Vec<Channel>,
    pub session: Session,
    pub downloads: Vec<DownloadSummary>,
    pub notices: Vec<AppNotice>,
    pub incoming: Vec<Incoming>,
    pub schedule_status: ScheduleStatus,
    pub autostart: Autostart,
    pub browser: BrowserIntegration,
    /// Handoffs that arrived before the UI listened, oldest first.
    pub handoffs: Vec<HandoffOffer>,
    pub torrent_incoming: TorrentIncoming,
}
