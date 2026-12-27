//! Serde mirror of `contracts/tauri-ipc.ts` (camelCase, unknown fields rejected).

mod add;
mod category;
mod channel;
mod details;
mod download;
mod error;
mod exclusion;
mod integration;
mod req;
mod settings;
mod torrent_incoming;
mod usage;

pub use add::*;
pub use category::*;
pub use channel::*;
pub use details::*;
pub use download::*;
pub use error::*;
pub use exclusion::*;
pub use integration::*;
pub use req::*;
pub use settings::*;
pub use torrent_incoming::*;
pub use usage::*;

/// Event names of the `Events` map (core -> UI).
pub mod events {
    pub const STATS_TICK: &str = "stats:tick";
    pub const CHANNELS_CHANGED: &str = "channels:changed";
    pub const SESSION_CHANGED: &str = "session:changed";
    pub const DOWNLOAD_CHANGED: &str = "download:changed";
    pub const DOWNLOAD_REMOVED: &str = "download:removed";
    pub const SETTINGS_CHANGED: &str = "settings:changed";
    pub const APP_INCOMING: &str = "app:incoming";
    pub const APP_NOTICE: &str = "app:notice";
    pub const SCHEDULE_CHANGED: &str = "schedule:changed";
    pub const BROWSER_CHANGED: &str = "browser:changed";
    pub const APP_HANDOFF: &str = "app:handoff";
    pub const APP_HANDOFF_EXPIRED: &str = "app:handoff-expired";
    pub const TORRENT_INCOMING_CHANGED: &str = "torrentIncoming:changed";
}
