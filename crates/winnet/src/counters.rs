//! Interface byte counters for channel speed (FR-022, D8). Blocks briefly: call via `spawn_blocking`.

use std::io;

use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};

use crate::win::win_err;

/// Total `(received, sent)` bytes of the interface since it came up (`GetIfEntry2`).
/// Blocks: call via `spawn_blocking`.
pub fn bytes(luid: u64) -> io::Result<(u64, u64)> {
    let mut row = MIB_IF_ROW2::default();
    row.InterfaceLuid.Value = luid;
    // SAFETY: `row` is writable and its LUID names the interface to read.
    let rc = unsafe { GetIfEntry2(&mut row) };
    if rc != NO_ERROR {
        return Err(win_err(rc));
    }
    Ok((row.InOctets, row.OutOctets))
}
