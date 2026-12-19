//! Helper timers (contracts/helper-pipe.md §Timers, §Launch).

use std::time::Duration;

/// `run` waits this long for the app to connect; nobody → exit 0.
pub const CLIENT_WAIT: Duration = Duration::from_secs(15);
/// The first frame must be a valid `hello` within this time.
pub const HELLO_WAIT: Duration = Duration::from_secs(5);
/// No message from the app for this long (it pings every 2 s) → restore and exit. Also covers
/// sleep/wake, after which the app's pings stop arriving in time.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(10);
