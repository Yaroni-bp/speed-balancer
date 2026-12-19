//! Read-only, unelevated leftover check after a crashed System-wide session (FR-020, ARCHITECTURE §5).
//! Everything here blocks on file or FFI calls: call via `spawn_blocking`.

use std::fs::File;
use std::io::{self, Read};
use std::net::IpAddr;
use std::path::PathBuf;

use sb_core::netplan::liveness::{OwnerProbe, filetime_to_unix_ms, owner_alive};
use sb_core::netplan::{Leftovers, LiveNet, LiveRoute, MAX_SNAPSHOT_BYTES, Snapshot, leftovers};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, FILETIME, STILL_ACTIVE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::FOLDERID_ProgramData;

use crate::adapters::{list, tun_luid};
use crate::pipe_security::process_image;
use crate::win::{known_folder, open_process};
use crate::{mib, routes};

const STATE_DIR: &str = "SpeedBalancer";
const SNAPSHOT_FILE: &str = "netstate.json";

/// `%ProgramData%\SpeedBalancer\netstate.json` (known-folder lookup, not the environment).
/// Blocks: call via `spawn_blocking`.
pub fn snapshot_path() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramData)?
        .join(STATE_DIR)
        .join(SNAPSHOT_FILE))
}

/// The crash snapshot, if one exists. Untrusted input: size-capped and parsed by `sb_core::netplan`.
/// Blocks: call via `spawn_blocking`.
pub fn read_snapshot() -> io::Result<Option<Snapshot>> {
    let file = match File::open(snapshot_path()?) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    // One byte over the cap is enough for `parse` to reject an oversized file.
    file.take(MAX_SNAPSHOT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Snapshot::parse(&bytes)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// True while the helper that wrote the snapshot still runs (then its own restore is pending).
/// PID + image name + creation time (`sb_core::netplan::liveness`), so a reused PID does not count.
/// Blocks: call via `spawn_blocking`.
pub fn helper_alive(snapshot: &Snapshot) -> bool {
    owner_alive(snapshot, &probe(snapshot.helper_pid))
}

/// Looks the PID up with `PROCESS_QUERY_LIMITED_INFORMATION` only (granted on elevated processes).
fn probe(pid: u32) -> OwnerProbe {
    let process = match open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
        Ok(process) => process,
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            return OwnerProbe::Denied;
        }
        Err(_) => return OwnerProbe::Gone,
    };
    let (Some(started_ms), Ok(Some(image))) = (running_since(&process), process_image(&process))
    else {
        return OwnerProbe::Gone;
    };
    OwnerProbe::Running { image, started_ms }
}

/// Creation time in Unix ms while the process still runs; `None` once it has exited.
pub(crate) fn running_since(process: &OwnedHandle) -> Option<i64> {
    let mut code = 0u32;
    // SAFETY: live handle; `code` is writable.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0
        || code != STILL_ACTIVE as u32
    {
        return None;
    }
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: live handle; the four FILETIMEs are writable.
    let ok = unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Some(filetime_to_unix_ms(ticks))
}

/// What the system looks like now, for the entries `snapshot` names (shared with the helper's restore).
/// Blocks: call via `spawn_blocking`.
pub fn live_net(snapshot: &Snapshot) -> io::Result<LiveNet> {
    let tun = tun_luid()?;
    let (routes, tun_ula) = match tun {
        Some(luid) => (tun_routes(luid)?, routes::has_tun_ula(luid)?),
        None => (Vec::new(), false),
    };
    // An interface that is gone has nothing left to revert.
    let if_settings = snapshot
        .if_settings
        .iter()
        .filter_map(|s| mib::if_flags(s.luid, s.family).ok())
        .collect();
    // `list` already leaves out loopback and the TUN; `kind` is set only for physical hardware.
    let physical_luids = list()?
        .into_iter()
        .filter(|a| a.kind.is_some())
        .map(|a| a.luid)
        .collect();
    Ok(LiveNet {
        tun_luid: tun,
        routes,
        if_settings,
        physical_luids,
        tun_ula,
    })
}

/// IPv4 and IPv6 routes on the TUN.
fn tun_routes(luid: u64) -> io::Result<Vec<LiveRoute>> {
    let v4 = mib::ipv4_routes()?
        .into_iter()
        .map(|r| (IpAddr::from(r.dest), r.prefix_len, r.luid));
    let v6 = mib::ipv6_routes()?
        .into_iter()
        .map(|r| (IpAddr::from(r.dest), r.prefix_len, r.luid));
    Ok(v4
        .chain(v6)
        .filter(|(_, _, owner)| *owner == luid)
        .map(|(dest, prefix_len, luid)| LiveRoute {
            dest,
            prefix_len,
            luid,
        })
        .collect())
}

/// Pending restore work for `snapshot` (same predicates as the helper's restore plan).
/// Blocks: call via `spawn_blocking`.
pub fn check(snapshot: &Snapshot) -> io::Result<Leftovers> {
    Ok(leftovers(snapshot, &live_net(snapshot)?))
}
