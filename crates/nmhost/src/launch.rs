//! Starts the app when a handoff finds no pipe (native-messaging.md §Behaviour). No handoff data
//! on the command line, ever.

use std::io;
use std::path::Path;

use sb_core::handoff::peer::image_dir;
use winnet::process::{PeerRule, start_detached};

const FROM_BROWSER_ARG: &str = "--from-browser";

/// `<own dir>\speedbalancer.exe --from-browser`, CWD = own dir, no inherited handles, job breakaway.
pub fn start_app(rule: &PeerRule) -> io::Result<()> {
    let dir =
        image_dir(rule.own_image()).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    start_detached(
        Path::new(rule.peer_image()),
        FROM_BROWSER_ARG,
        Path::new(dir),
    )
}
