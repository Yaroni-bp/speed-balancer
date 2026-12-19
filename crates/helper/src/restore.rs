//! One blocking restore for every trigger (FR-020), executing `sb_core::netplan::restore_plan`:
//! only what the helper created, only where it is still in place. Never call it on a runtime thread.

use sb_core::netplan::{RestoreStep, Snapshot, restore_plan};
use winnet::statedir::{StateDir, StateDirError};
use winnet::{ifsettings, leftovers, routes};

use crate::snapshot::blank;

/// Result of restoring from the on-disk snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskRestore {
    /// No snapshot: nothing to do.
    Clean,
    /// A snapshot was undone and deleted.
    Restored,
    /// The helper that wrote it still runs; its own restore is pending, so nothing was touched.
    OwnerAlive,
}

/// Restores what the snapshot on disk records, then deletes it. Any step that fails keeps the
/// snapshot (so the app still offers Restore) and returns `Err`.
pub fn from_disk(dir: &StateDir) -> Result<DiskRestore, StateDirError> {
    let snapshot = match dir.read_snapshot() {
        Ok(None) => return Ok(DiskRestore::Clean),
        Ok(Some(s)) => s,
        Err(StateDirError::Invalid) => {
            // Nothing in it can be trusted; the fixed-GUID TUN is still found by its GUID.
            tracing::warn!("snapshot rejected: invalid file");
            blank(0, 0)
        }
        Err(e) => return Err(e),
    };
    let others = snapshot.helper_pid != std::process::id();
    if others && leftovers::helper_alive(&snapshot) {
        tracing::warn!("restore skipped: the helper that wrote the snapshot still runs");
        return Ok(DiskRestore::OwnerAlive);
    }
    if !undo(&snapshot) {
        return Err(StateDirError::Io(std::io::Error::other(
            "restore step failed",
        )));
    }
    dir.delete_snapshot()?;
    Ok(DiskRestore::Restored)
}

/// Undoes `snapshot` against the live system; `true` when every route and flag step succeeded.
/// The TUN itself is closed by its owner (dropping the device removes a Wintun adapter); a leftover
/// adapter without routes carries no traffic, so it is only logged.
pub fn undo(snapshot: &Snapshot) -> bool {
    let live = match leftovers::live_net(snapshot) {
        Ok(live) => live,
        Err(e) => {
            tracing::warn!(error = %e, "restore failed: cannot read the network state");
            return false;
        }
    };
    let mut ok = true;
    for step in restore_plan(snapshot, &live) {
        ok &= run_step(step);
    }
    ok
}

fn run_step(step: RestoreStep) -> bool {
    let result = match step {
        RestoreStep::DeleteRoute { prefix, luid } => routes::delete_capture(luid, prefix),
        RestoreStep::RemoveUla { luid } => routes::remove_tun_ula(luid),
        RestoreStep::RevertIfSetting { luid, family } => {
            ifsettings::restore_weak_host_send(luid, family)
        }
        RestoreStep::RemoveTun { .. } => {
            tracing::info!("product adapter still present; it is removed when its owner exits");
            Ok(())
        }
    };
    if let Err(e) = &result {
        tracing::warn!(?step, error = %e, "restore step failed");
    }
    result.is_ok()
}
