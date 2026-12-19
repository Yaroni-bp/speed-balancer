//! Is the helper that wrote a snapshot still running? A PID alone can be reused, so the process must
//! also be `sb-helper.exe` and older than the snapshot (a reused PID belongs to a newer process).

use super::Snapshot;

/// Image file name of the elevated helper.
pub const HELPER_IMAGE: &str = "sb-helper.exe";
/// Milliseconds between 1601-01-01 (FILETIME epoch) and 1970-01-01 (Unix epoch).
const FILETIME_UNIX_OFFSET_MS: i64 = 11_644_473_600_000;
const FILETIME_TICKS_PER_MS: u64 = 10_000;

/// What a process lookup by the snapshot's PID found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerProbe {
    /// No process with that PID, or it has exited.
    Gone,
    /// The process exists but refused the query; the helper's own lock is the real guard.
    Denied,
    /// A running process: its full image path and creation time (Unix ms).
    Running { image: String, started_ms: i64 },
}

/// True only for a running `sb-helper.exe` created no later than the snapshot.
pub fn owner_alive(snapshot: &Snapshot, probe: &OwnerProbe) -> bool {
    match probe {
        OwnerProbe::Gone | OwnerProbe::Denied => false,
        OwnerProbe::Running { image, started_ms } => {
            snapshot.helper_pid != 0 && is_helper_image(image) && *started_ms <= snapshot.created_at
        }
    }
}

/// Compares only the file name (case-insensitive): short or `\\?\` path forms must not matter.
pub fn is_helper_image(image: &str) -> bool {
    let name = image.rsplit(['\\', '/']).next().unwrap_or(image);
    name.eq_ignore_ascii_case(HELPER_IMAGE)
}

/// A Win32 FILETIME (100 ns ticks since 1601, as one u64) in Unix milliseconds.
pub fn filetime_to_unix_ms(ticks: u64) -> i64 {
    let ms = i64::try_from(ticks / FILETIME_TICKS_PER_MS).unwrap_or(i64::MAX);
    ms - FILETIME_UNIX_OFFSET_MS
}
