use serde::{Deserialize, Serialize};

use super::{ChannelId, DownloadId};

/// Full source for the drawer's Copy button; torrents expose only the info-hash (magnets may carry passkeys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DownloadSource {
    Url { url: String },
    Torrent { info_hash: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TorrentFileDetail {
    pub index: u32,
    pub path: String,
    pub size_bytes: u64,
    pub selected: bool,
}

/// Static drawer data (`download_details`); live numbers ride on `StatsTick.focus`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadDetails {
    pub id: DownloadId,
    pub source: DownloadSource,
    /// Torrent only, ordered by `index`; `None` for HTTP.
    pub files: Option<Vec<TorrentFileDetail>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelSegments {
    pub id: ChannelId,
    pub done: u64,
    pub active: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SegmentCounts {
    pub done: u64,
    pub active: u64,
    pub remaining: u64,
    pub per_channel: Vec<ChannelSegments>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelPeers {
    pub id: ChannelId,
    pub peers: u32,
}

/// Live drawer data for the focused item, sent inside every `stats:tick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadFocusLive {
    pub id: DownloadId,
    pub segments: Option<SegmentCounts>,
    pub peers_by_channel: Option<Vec<ChannelPeers>>,
    pub file_done_bytes: Option<Vec<u64>>,
}
