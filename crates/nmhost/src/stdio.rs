//! The one request and the one reply on the browser's stdio (native-messaging.md §Framing).

use std::io;
use std::time::Duration;

use sb_core::handoff::{HostToExt, read_frame, write_frame};

/// Stdin share of the 7 s budget (native-messaging.md §Time budget).
const READ_DEADLINE: Duration = Duration::from_millis(500);

/// The request body, or `None` on a bad length, short read or the 0.5 s deadline.
pub fn read_request() -> Option<Vec<u8>> {
    crate::with_deadline(READ_DEADLINE, || read_frame(&mut io::stdin().lock()).ok())
}

/// Nothing else ever writes to stdout: it is the browser's channel.
pub fn write_reply(reply: &HostToExt) -> io::Result<()> {
    write_frame(&mut io::stdout().lock(), reply)
}
