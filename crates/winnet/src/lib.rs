//! Windows-only network and shell functions on `sb-core` types (ARCHITECTURE §2).
//! FFI calls block briefly: async callers run them via `spawn_blocking` unless a function's doc says otherwise.
#![cfg(windows)]
#![warn(clippy::undocumented_unsafe_blocks)]

// App side (unelevated, T011).
pub mod adapters;
pub mod bind;
pub mod counters;
pub mod elevate;
pub mod frames;
pub mod leftovers;
pub mod metered;
pub mod pipe_client;
pub mod shell;
// App side, added by T013: download file helpers and the first-run locale.
pub mod file;
pub mod locale;
// Added by T031: own HKCU Run value + local wall clock (the latter for T032's scheduler).
pub mod autostart;
pub mod clock;
// Added by T055: connection owners (app + helper) and exe icons (app).
pub mod icon;
pub mod owner;

// Helper side (elevated, T012).
pub mod ifsettings;
pub mod pinned;
pub mod pipe_security;
pub mod process;
pub mod routes;
pub mod statedir;

mod acl;
mod mib;
mod win;
