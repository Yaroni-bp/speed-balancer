//! Windows implementations of the sb-engine platform traits, on top of winnet.

mod apps;
mod autostart;
mod clock;
mod helper_link;
mod net;
mod shell;
mod system;

pub use apps::WinApps;
pub use autostart::WinAutostart;
pub use clock::WinClock;
pub use net::WinNet;
pub use shell::WinShell;
pub use system::WinSystem;
