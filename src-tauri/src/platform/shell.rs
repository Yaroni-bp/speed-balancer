//! `Shell` via winnet: open a stored path, write Mark-of-the-Web.

use std::io;
use std::path::Path;

use sb_engine::platform::{Shell, ZONE_IDENTIFIER_CONTENT};

pub struct WinShell;

impl Shell for WinShell {
    /// The engine passes only paths from the store, after the file-identity check (T008b).
    fn open(&self, path: &Path) -> io::Result<()> {
        winnet::shell::open(path)
    }

    fn mark_of_the_web(&self, path: &Path) -> io::Result<()> {
        winnet::file::write_zone_identifier(path, ZONE_IDENTIFIER_CONTENT)
    }
}
