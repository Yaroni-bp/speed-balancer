use serde::{Deserialize, Serialize};

/// Whether incoming torrent peers are accepted right now (FR-078, ARCHITECTURE §18.9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentIncomingState {
    #[default]
    Off,
    /// No torrent session or no usable channel yet.
    Waiting,
    Listening,
    /// Paused by the System-wide mode.
    SystemWide,
    PortBusy,
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TorrentIncoming {
    pub state: TorrentIncomingState,
    /// `None` until one was chosen.
    pub port: Option<u16>,
}
