//! The engine's only doors to the OS. Windows implementations live in `src-tauri/src/platform/`
//! (via winnet); `testkit` provides loopback fakes. All traits are object-safe and `Send + Sync`.

use std::fs::File;
use std::future::Future;
use std::io;
#[cfg(any(test, feature = "testkit"))]
use std::net::{IpAddr, SocketAddr};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4, TcpListener};
use std::path::Path;
use std::pin::Pin;

use sb_core::api::{
    AppNotice, AutostartApproval, Balancing, BrowserIntegration, Channel, ChannelId,
    DownloadRemoved, DownloadSummary, HandoffIdReq, HandoffOffer, Session, Settings, StatsTick,
    TorrentIncoming,
};
use sb_core::channel::AdapterInfo;
use sb_core::exclusions::ExclusionKey;
use sb_core::ipc::{ChannelBytes, ChannelSpec};
use sb_core::netplan::IpFamily;
use sb_core::schedule::LocalDateTime;
use serde::{Deserialize, Serialize};
use socket2::Socket;
use tokio::sync::mpsc;

pub use crate::caps::CapToast;
use crate::error::EngineError;
pub use crate::schedule::{ScheduleChange, ScheduleToast};

/// Name of the core-only 90 % cap toast event; never sent to the webview (not in the contract).
pub const CAP_WARNING_EVENT: &str = "core:capWarning";

/// Boxed future for async trait methods (no `async-trait` dependency).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Alternate data stream that marks a downloaded file as coming from the internet.
pub const ZONE_IDENTIFIER_STREAM: &str = "Zone.Identifier";
/// Exact stream content: Internet zone (Mark-of-the-Web, ZoneId=3).
pub const ZONE_IDENTIFIER_CONTENT: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";

/// One network adapter as the OS reports it; VPN and virtual adapters included (the engine classifies).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// Adapter GUID, lowercase, with braces.
    pub id: ChannelId,
    pub info: AdapterInfo,
    pub luid: u64,
    pub if_index: u32,
    pub ipv4: Option<Ipv4Addr>,
    pub ipv6: Option<Ipv6Addr>,
    /// Operationally up with at least one address.
    pub up: bool,
}

/// Interface byte counters since boot (GetIfEntry2 on Windows).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Adapters, binding and counters. Methods are synchronous; the engine calls the slow ones off the runtime.
pub trait NetPlatform: Send + Sync + 'static {
    fn adapters(&self) -> io::Result<Vec<Adapter>>;
    /// Fires on every adapter or address change; called once at engine start.
    fn watch(&self) -> mpsc::Receiver<()>;
    /// Pins `socket` to the channel's adapter before connect (IP_UNICAST_IF on Windows).
    fn bind(&self, socket: &Socket, channel: &ChannelId, family: IpFamily) -> io::Result<()>;
    /// Listener for incoming peers on the channel's own IPv4 `addr`, exclusive and pinned like `bind`.
    /// Any other address is refused, the unspecified one and loopback included; never a fallback.
    fn listen(&self, channel: &ChannelId, addr: SocketAddrV4) -> io::Result<TcpListener>;
    fn counters(&self, channel: &ChannelId) -> Option<Counters>;
    /// Channel of the Windows default route.
    fn default_channel(&self) -> Option<ChannelId>;
    fn metered(&self, channel: &ChannelId) -> bool;
    /// Sparse flag before preallocating a `.sbpart` file.
    fn mark_sparse(&self, file: &File) -> io::Result<()>;
    /// Identity of an open file (GetFileInformationByHandle on Windows), recorded at finish.
    fn file_id(&self, file: &File) -> io::Result<FileId>;
    /// Testkit only: its servers and channels live on loopback, which `ChannelClient` refuses.
    #[cfg(any(test, feature = "testkit"))]
    fn allow_loopback(&self) -> bool {
        false
    }
    /// Testkit only: the addresses of a made-up host name, instead of the system resolver.
    #[cfg(any(test, feature = "testkit"))]
    fn host_addrs(&self, _host: &str) -> Option<Vec<IpAddr>> {
        None
    }
    /// Testkit only: told about every address right before the TCP connect.
    #[cfg(any(test, feature = "testkit"))]
    fn dialing(&self, _addr: SocketAddr) {}
}

/// Which file on disk an item wrote (volume serial + file index): survives a rename, not a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileId {
    pub volume: u64,
    pub index: u64,
}

/// Parameters of a System-wide start (the helper launch + `start` message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartSpec {
    /// Correlation id shared by app and helper logs.
    pub session_id: String,
    pub balancing: Balancing,
    pub channels: Vec<ChannelSpec>,
}

/// Result of the read-only leftover check after a crash (ARCHITECTURE §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftoverStatus {
    /// No snapshot, or its helper is still alive: nothing to report.
    Clean,
    /// A snapshot was left but every change is already gone.
    NothingLeft,
    /// Changes remain and need the elevated restore.
    RestoreNeeded,
}

/// The elevated helper, seen from the app.
pub trait SystemMode: Send + Sync + 'static {
    fn start(&self, spec: StartSpec) -> BoxFuture<'_, Result<(), EngineError>>;
    fn update(&self, channels: Vec<ChannelSpec>) -> BoxFuture<'_, Result<(), EngineError>>;
    fn set_balancing(&self, balancing: Balancing) -> BoxFuture<'_, Result<(), EngineError>>;
    fn stop(&self) -> BoxFuture<'_, Result<(), EngineError>>;
    fn leftover_check(&self) -> BoxFuture<'_, LeftoverStatus>;
    /// User-initiated elevated restore; `true` when something was undone.
    fn restore(&self) -> BoxFuture<'_, Result<bool, EngineError>>;
    /// Whole D31 key set (`setExclusions`); only while a System-wide session runs.
    fn set_exclusions(&self, keys: Vec<ExclusionKey>) -> BoxFuture<'_, Result<(), EngineError>>;
    /// `channelBytes` of the latest `pong` (empty before the first one and after each `start`).
    fn channel_bytes(&self) -> Vec<ChannelBytes>;
}

/// One exe that owns a TCP/UDP endpoint right now ("Add app", FR-061).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    /// Image path as `QueryFullProcessImageNameW` returns it (UTF-8; invalid UTF-16 is skipped).
    pub path: String,
}

/// Unelevated process and icon lookups for exclusions. Slow and blocking: called off the runtime.
pub trait AppsPlatform: Send + Sync + 'static {
    fn apps_with_connections(&self) -> Vec<AppEntry>;
    /// 32 px PNG of the exe's icon, `None` when it has none or cannot be read.
    fn exe_icon_png(&self, exe: &Path) -> Option<Vec<u8>>;
}

/// Core -> UI events (`Events` in tauri-ipc.ts, except `app:incoming`, which src-tauri emits).
/// Serializes as the bare payload; `name()` is the event name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum EngineEvent {
    StatsTick(StatsTick),
    ChannelsChanged(Vec<Channel>),
    SessionChanged(Session),
    DownloadChanged(DownloadSummary),
    DownloadRemoved(DownloadRemoved),
    SettingsChanged(Settings),
    Notice(AppNotice),
    /// `schedule:changed`; the wire payload is the bare `ScheduleStatus`.
    ScheduleChanged(ScheduleChange),
    BrowserChanged(BrowserIntegration),
    /// `app:handoff`: the offer only (no cookies, referrer or UA); src-tauri also shows the window.
    Handoff(HandoffOffer),
    HandoffExpired(HandoffIdReq),
    TorrentIncomingChanged(TorrentIncoming),
    /// Core only (native 90 % toast, FR-059); the UI learns usage from `channels:changed`.
    #[serde(skip)]
    CapWarning(CapToast),
}

impl EngineEvent {
    pub fn name(&self) -> &'static str {
        use sb_core::api::events;
        match self {
            Self::StatsTick(_) => events::STATS_TICK,
            Self::ChannelsChanged(_) => events::CHANNELS_CHANGED,
            Self::SessionChanged(_) => events::SESSION_CHANGED,
            Self::DownloadChanged(_) => events::DOWNLOAD_CHANGED,
            Self::DownloadRemoved(_) => events::DOWNLOAD_REMOVED,
            Self::SettingsChanged(_) => events::SETTINGS_CHANGED,
            Self::Notice(_) => events::APP_NOTICE,
            Self::ScheduleChanged(_) => events::SCHEDULE_CHANGED,
            Self::BrowserChanged(_) => events::BROWSER_CHANGED,
            Self::Handoff(_) => events::APP_HANDOFF,
            Self::HandoffExpired(_) => events::APP_HANDOFF_EXPIRED,
            Self::TorrentIncomingChanged(_) => events::TORRENT_INCOMING_CHANGED,
            Self::CapWarning(_) => CAP_WARNING_EVENT,
        }
    }
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: EngineEvent);
}

/// The user's desktop: open files/folders and tag downloaded files.
pub trait Shell: Send + Sync + 'static {
    /// Opens a path taken from the store (never from the UI).
    fn open(&self, path: &Path) -> io::Result<()>;
    /// Writes `ZONE_IDENTIFIER_CONTENT` into the file's `Zone.Identifier` stream.
    fn mark_of_the_web(&self, path: &Path) -> io::Result<()>;
}

/// Local wall clock with Windows' own time-zone rules (D19); testkit uses a fixed offset.
pub trait LocalClock: Send + Sync + 'static {
    fn now_local(&self) -> LocalDateTime;
    /// A DST-gap minute maps to the next valid minute; a repeated minute to its first occurrence.
    fn to_epoch_ms(&self, local: LocalDateTime) -> i64;
}

/// The app's own HKCU Run value and its Windows "Startup apps" approval (D21); nothing else is touched.
pub trait Autostart: Send + Sync + 'static {
    /// The Run value's command line, `None` when absent.
    fn read_own(&self) -> io::Result<Option<String>>;
    fn write_own(&self, command: &str) -> io::Result<()>;
    /// Absent already counts as success.
    fn delete_own(&self) -> io::Result<()>;
    /// Read only (StartupApproved); missing = approved.
    fn approval(&self) -> io::Result<AutostartApproval>;
}
