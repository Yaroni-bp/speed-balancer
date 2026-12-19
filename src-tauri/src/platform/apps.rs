//! `AppsPlatform` via winnet: owner tables → PIDs → image paths (query-limited, read-only), and the
//! resource-only exe icon. Both block; the engine calls them off the runtime.

use std::collections::HashSet;
use std::path::Path;

use sb_engine::platform::{AppEntry, AppsPlatform};
use winnet::owner::{self, Pid, SYSTEM_PIDS};

#[derive(Debug, Default)]
pub struct WinApps;

impl AppsPlatform for WinApps {
    fn apps_with_connections(&self) -> Vec<AppEntry> {
        let owners = match owner::connection_owners() {
            Ok(owners) => owners,
            Err(e) => {
                tracing::warn!(kind = ?e.kind(), "owner tables unreadable");
                return Vec::new();
            }
        };
        let pids: HashSet<Pid> = owners
            .into_iter()
            .map(|(_, _, pid)| pid)
            .filter(|pid| !SYSTEM_PIDS.contains(pid))
            .collect();
        let mut seen = HashSet::new();
        pids.into_iter()
            .filter_map(owner::process_image)
            .filter(|path| seen.insert(path.clone()))
            .map(|path| AppEntry { path })
            .collect()
    }

    fn exe_icon_png(&self, exe: &Path) -> Option<Vec<u8>> {
        winnet::icon::exe_icon_png(exe.to_str()?)
    }
}
