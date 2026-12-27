//! Torrent engine via librqbit (FR-013..015): metadata check, session with peers through the
//! in-process SOCKS5 server, add/pause/resume/remove and live status. The librqbit session starts
//! on the first torrent action (or at launch when torrent items exist), never otherwise.

mod add;
mod control;
mod delete;
mod fetch;
mod hold;
mod incoming;
mod inspect;
mod layout;
mod progress;
mod release;
mod restart;
mod schedule_hold;
mod seed;
mod session;
mod status;
mod trackers;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sb_core::api::{ChannelId, DownloadId, SeedPauseReason, SourceToken};
use tokio::sync::{Notify, RwLock, watch};

pub use delete::DeletePolicy;
pub(crate) use incoming::run_incoming;
pub use inspect::{InspectedTorrent, inspect_bytes};
pub use seed::{
    PieceLayout, PlanFile, SEED_SHARE_MODE, SeedPlan, SeedPlans, SeedStorage, SeedStorageFactory,
    open_for_seed, seed_session_options, stamp_of,
};
pub(crate) use session::resume_at_launch;
pub use status::{NO_PEERS_FOR, channel_split, looking_for_peers};
pub use trackers::tracker_allowed;

use crate::net::lock;
use crate::store::DownloadRecord;

/// An inspected torrent waits this long for `download_add` (SourceToken lifetime).
const TOKEN_TTL: Duration = Duration::from_secs(10 * 60);

/// Runtime numbers of one torrent item (not persisted).
#[derive(Debug, Clone, Default)]
pub(crate) struct LiveView {
    pub(crate) peers: u32,
    pub(crate) seeds: u32,
    pub(crate) done_bytes: u64,
    pub(crate) bps: u64,
    pub(crate) eta_sec: Option<u64>,
    pub(crate) looking: bool,
    /// Last tick that saw a peer, or when the item (re)started.
    pub(crate) last_peer: Option<Instant>,
    /// Tunnel rx per channel when the item last started (for `DownloadLive.channels`).
    pub(crate) baseline: HashMap<ChannelId, u64>,
    /// Seeding: upload speed, bytes verified while `checking`, why nothing uploads.
    pub(crate) up_bps: u64,
    pub(crate) checked_bytes: u64,
    pub(crate) seed_pause: Option<SeedPauseReason>,
    /// librqbit's per-run upload counter at the last tick (it restarts at 0 after a pause).
    pub(crate) uploaded_seen: u64,
    pub(crate) uploaded_saved: Option<Instant>,
}

#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub(crate) record: DownloadRecord,
    pub(crate) live: LiveView,
}

struct Pending {
    torrent: InspectedTorrent,
    at: Instant,
}

/// Torrent state held by `Engine`.
pub(crate) struct TorrentState {
    /// Read-held by operations on the download session, write-held while it is replaced. Never
    /// nested (a waiting writer blocks new readers); taken before `running`.
    swap: RwLock<()>,
    /// Bumped when the download session is about to be replaced.
    session_gen: watch::Sender<u64>,
    pub(crate) incoming: incoming::IncomingState,
    running: tokio::sync::Mutex<Option<session::Running>>,
    loaded: tokio::sync::OnceCell<()>,
    items: Mutex<BTreeMap<DownloadId, Item>>,
    pending: Mutex<HashMap<SourceToken, Pending>>,
    inspects: Mutex<HashMap<String, Arc<Notify>>>,
    /// Torrent traffic per channel (bytes/s) from the tunnel counters; feeds the peer picker.
    speeds: Mutex<HashMap<ChannelId, u64>>,
    /// Torrents moving bytes at the last status tick (the per-channel numbers need exactly one).
    transferring: AtomicUsize,
    dht: AtomicBool,
    seed: seed::SeedState,
}

impl Default for TorrentState {
    fn default() -> Self {
        Self {
            swap: RwLock::default(),
            session_gen: watch::Sender::new(0),
            incoming: incoming::IncomingState::default(),
            running: tokio::sync::Mutex::new(None),
            loaded: tokio::sync::OnceCell::new(),
            items: Mutex::new(BTreeMap::new()),
            pending: Mutex::new(HashMap::new()),
            inspects: Mutex::new(HashMap::new()),
            speeds: Mutex::new(HashMap::new()),
            transferring: AtomicUsize::new(0),
            dht: AtomicBool::new(true),
            seed: seed::SeedState::default(),
        }
    }
}

impl std::fmt::Debug for TorrentState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TorrentState").finish_non_exhaustive()
    }
}

impl TorrentState {
    fn items(&self) -> MutexGuard<'_, BTreeMap<DownloadId, Item>> {
        lock(&self.items)
    }

    fn is_listed(&self, info_hash: &str) -> bool {
        self.items().values().any(|item| {
            item.record
                .torrent
                .as_ref()
                .is_some_and(|t| t.info_hash == info_hash)
        })
    }

    /// Stores an inspected torrent under a new token; expired ones are dropped.
    fn remember(&self, token: SourceToken, torrent: InspectedTorrent) {
        let mut pending = lock(&self.pending);
        pending.retain(|_, p| p.at.elapsed() < TOKEN_TTL);
        let at = Instant::now();
        pending.insert(token, Pending { torrent, at });
    }

    fn take_pending(&self, token: &str) -> Option<InspectedTorrent> {
        let pending = lock(&self.pending).remove(token)?;
        (pending.at.elapsed() < TOKEN_TTL).then_some(pending.torrent)
    }

    fn speeds(&self) -> HashMap<ChannelId, u64> {
        lock(&self.speeds).clone()
    }

    /// Stops incoming peers, both librqbit sessions and the SOCKS server (engine shutdown).
    pub(crate) fn stop(&self) {
        self.incoming.stop();
        self.seed.stop();
        if let Ok(mut running) = self.running.try_lock()
            && let Some(running) = running.take()
        {
            running.stop();
        }
    }
}
