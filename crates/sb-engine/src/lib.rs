//! Async app engine (tokio): channels, downloads, torrents, SOCKS5, session, store, stats.
//! Talks to the OS only through the traits in `platform`.

pub mod autostart;
pub mod caps;
pub mod categories;
pub mod channels;
pub mod details;
pub mod engine;
pub mod error;
pub mod exclusions;
pub mod handoff;
pub mod http;
pub mod ids;
pub mod ledger;
pub mod net;
pub mod platform;
pub mod queue;
mod quit;
pub mod ratelimit;
pub mod schedule;
pub mod session;
pub mod socks;
pub mod stats;
pub mod store;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod torrent;
pub mod usage;

pub use engine::{Engine, EngineConfig, Platform, Timing};
pub use error::EngineError;
