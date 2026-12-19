//! `Autostart` via winnet: the app's own HKCU Run value and its StartupApproved state (read only).

use std::io;

use sb_core::api::AutostartApproval;
use sb_engine::platform::Autostart;
use winnet::autostart;

pub struct WinAutostart;

impl Autostart for WinAutostart {
    fn read_own(&self) -> io::Result<Option<String>> {
        autostart::read_own()
    }

    fn write_own(&self, command: &str) -> io::Result<()> {
        autostart::write_own(command)
    }

    fn delete_own(&self) -> io::Result<()> {
        autostart::delete_own()
    }

    fn approval(&self) -> io::Result<AutostartApproval> {
        autostart::approval()
    }
}
