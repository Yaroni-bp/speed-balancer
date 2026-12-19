//! Seeding session without file locks (L12, ARCHITECTURE §15.4, D15/D16): plans, read-only
//! storage, the seeding session, start/stop, the file watcher and the channel gate.

mod gate;
mod plans;
mod session;
mod start;
mod storage;
mod watch;

use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use librqbit::Session;

pub use plans::{PlanFile, SEED_SHARE_MODE, SeedPlan, SeedPlans, open_for_seed, stamp_of};
pub use session::seed_session_options;
pub use storage::{PieceLayout, SeedStorage, SeedStorageFactory};

/// Seeding state held by `TorrentState`.
#[derive(Default)]
pub(super) struct SeedState {
    running: tokio::sync::Mutex<Option<Arc<Session>>>,
    plans: Arc<SeedPlans>,
    idle_since: Mutex<Option<Instant>>,
    /// Status ticks seen; the watcher runs on every `WATCH_EVERY`-th.
    ticks: AtomicU32,
}

impl SeedState {
    /// Engine shutdown: dropping the session ends its torrents (nothing is persisted).
    pub(super) fn stop(&self) {
        if let Ok(mut running) = self.running.try_lock() {
            running.take();
        }
    }
}
