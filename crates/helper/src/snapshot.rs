//! Session journal: the in-memory `netstate.json` written through the checked state dir before
//! every adapter, if-setting and route change (FR-020), so a crash at any point can be undone.

use sb_core::netplan::{
    CapturePrefix, IfSetting, RouteRecord, SNAPSHOT_VERSION, Snapshot, TUN_GUID, TunRecord,
};
use sb_core::schedule::now_ms;
use winnet::statedir::{StateDir, StateDirError};

pub struct Journal {
    dir: &'static StateDir,
    snap: Snapshot,
}

impl Journal {
    /// Writes the first record (TUN not created yet) before anything changes.
    pub fn begin(dir: &'static StateDir) -> Result<Self, StateDirError> {
        let snap = blank(std::process::id(), now_ms());
        dir.write_snapshot(&snap)?;
        Ok(Self { dir, snap })
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    pub fn record_tun(&mut self, luid: u64) -> Result<(), StateDirError> {
        self.snap.tun.luid = luid;
        self.dir.write_snapshot(&self.snap)
    }

    /// Records the original flags of an adapter before the helper turns them off.
    pub fn record_if_setting(&mut self, original: IfSetting) -> Result<(), StateDirError> {
        self.snap.if_settings.push(original);
        self.dir.write_snapshot(&self.snap)
    }

    /// True when an adapter's originals are already recorded (they are recorded once per session).
    pub fn has_if_setting(&self, luid: u64) -> bool {
        self.snap.if_settings.iter().any(|s| s.luid == luid)
    }

    /// Records capture routes on the TUN before they are added (IPv4 pair, later the IPv6 pair).
    pub fn record_routes(&mut self, prefixes: &[CapturePrefix]) -> Result<(), StateDirError> {
        let luid = self.snap.tun.luid;
        self.snap
            .routes
            .extend(prefixes.iter().map(|p| RouteRecord {
                prefix: p.as_str().to_owned(),
                luid,
            }));
        self.dir.write_snapshot(&self.snap)
    }
}

/// A snapshot that records nothing yet (also stands in for a rejected file during restore).
pub fn blank(helper_pid: u32, created_at: i64) -> Snapshot {
    Snapshot {
        version: SNAPSHOT_VERSION,
        created_at,
        helper_pid,
        tun: TunRecord {
            guid: TUN_GUID.to_owned(),
            luid: 0,
        },
        routes: Vec::new(),
        if_settings: Vec::new(),
    }
}
