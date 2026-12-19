//! L06 owner lookup (ARCHITECTURE §16.4, R46): local port of a flow's first packet -> owning PID (owner
//! tables, one snapshot per 250 ms at most) -> image path (cached by PID + creation time) -> D31 key.
//! Read-only: query-limited handles, the image file is never opened. Any failure -> `None` (normal rule).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sb_core::exclusions::{ExclusionKey, key};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::spawn_blocking;
use winnet::owner::{LocalPort, Pid, ProcessQuery, Proto, SYSTEM_PIDS, connection_owners};

/// A lookup slower than this leaves the flow to the normal rule (FR-063).
const BUDGET: Duration = Duration::from_millis(10);
/// Owner-table snapshot lifetime, and the least time between two refreshes whatever the miss rate.
const SNAPSHOT_TTL: Duration = Duration::from_millis(250);
/// PID + creation time -> key entries; the cache starts over when full.
const MAX_IMAGES: usize = 1024;
const STATS_INTERVAL: Duration = Duration::from_secs(60);
/// Blocking lookups (table refresh, image query) alive at once; past it a flow takes the normal rule.
/// Timed-out lookups keep their slot until they end, so a flood cannot fill the blocking pool (R46 L2).
const MAX_LIVE_LOOKUPS: usize = 4;

/// What one owner-table row tells about a port: one owner, or several (shared port -> unknown).
#[derive(Clone, Copy)]
enum Owner {
    One(Pid),
    Shared,
}

impl Owner {
    /// A port shared by several processes is unknown.
    fn pid(self) -> Option<Pid> {
        match self {
            Self::One(pid) => Some(pid),
            Self::Shared => None,
        }
    }
}

#[derive(Default)]
struct State {
    ports: HashMap<(Proto, LocalPort), Owner>,
    /// When the current snapshot was taken.
    taken: Option<Instant>,
    /// When the last refresh started (the rate limit counts attempts, failed ones too).
    attempted: Option<Instant>,
    refreshing: bool,
    images: HashMap<(Pid, i64), Option<ExclusionKey>>,
}

/// Per-minute counts for the log (never a path, key or PID).
#[derive(Default)]
struct Stats {
    excluded: AtomicU64,
    misses: AtomicU64,
    timeouts: AtomicU64,
    /// Lookups skipped because [`MAX_LIVE_LOOKUPS`] were running.
    busy: AtomicU64,
    logged: Mutex<Option<Instant>>,
}

/// One session's lookup state; dropped with the session's packet loop.
pub struct Owners {
    state: Mutex<State>,
    /// Bumped after every refresh, so lookups waiting on one re-read the snapshot.
    refreshed: watch::Sender<u64>,
    stats: Stats,
    own_pid: Pid,
    live: Arc<Semaphore>,
}

/// Next step of a port lookup, decided under the state lock.
enum Step {
    Found(Option<Pid>),
    Refresh(OwnedSemaphorePermit),
    Wait(watch::Receiver<u64>),
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic aborts the helper (panic hook), so a poisoned lock is never observed in use.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Owners {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            refreshed: watch::Sender::new(0),
            stats: Stats::default(),
            own_pid: std::process::id(),
            live: Arc::new(Semaphore::new(MAX_LIVE_LOOKUPS)),
        })
    }

    /// D31 key of the process owning local `port`, or `None` after [`BUDGET`] or on any failure.
    pub async fn key_of(self: &Arc<Self>, proto: Proto, port: LocalPort) -> Option<ExclusionKey> {
        let found = tokio::time::timeout(BUDGET, self.lookup(proto, port)).await;
        let key = match found {
            Ok(key) => key,
            Err(_) => {
                self.stats.timeouts.fetch_add(1, Ordering::Relaxed);
                None
            }
        };
        self.log_stats();
        key
    }

    /// Counts a flow that went the excluded way.
    pub fn count_excluded(&self) {
        self.stats.excluded.fetch_add(1, Ordering::Relaxed);
    }

    async fn lookup(self: &Arc<Self>, proto: Proto, port: LocalPort) -> Option<ExclusionKey> {
        let Some(pid) = self.pid_of(proto, port).await else {
            self.stats.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        let permit = self.live_slot()?;
        let owners = Arc::clone(self);
        spawn_blocking(move || owners.image_key(pid, permit))
            .await
            .ok()
            .flatten()
    }

    async fn pid_of(self: &Arc<Self>, proto: Proto, port: LocalPort) -> Option<Pid> {
        match self.step(proto, port, Instant::now()) {
            Step::Found(pid) => pid,
            Step::Refresh(permit) => {
                // The refresh stores its own result, so a lookup that times out still leaves it behind.
                let owners = Arc::clone(self);
                spawn_blocking(move || owners.refresh(permit)).await.ok()?;
                self.cached(proto, port)
            }
            Step::Wait(mut refreshed) => {
                refreshed.changed().await.ok()?;
                self.cached(proto, port)
            }
        }
    }

    /// A fresh snapshot answers; else join a running refresh, start one if the rate limit allows, or miss.
    fn step(&self, proto: Proto, port: LocalPort, now: Instant) -> Step {
        let mut st = lock(&self.state);
        let fresh = st
            .taken
            .is_some_and(|t| now.duration_since(t) < SNAPSHOT_TTL);
        let hit = st.ports.get(&(proto, port)).copied();
        if fresh && let Some(owner) = hit {
            return Step::Found(owner.pid());
        }
        if st.refreshing {
            return Step::Wait(self.refreshed.subscribe());
        }
        if st
            .attempted
            .is_some_and(|t| now.duration_since(t) < SNAPSHOT_TTL)
        {
            return Step::Found(None);
        }
        let Some(permit) = self.live_slot() else {
            return Step::Found(None);
        };
        st.attempted = Some(now);
        st.refreshing = true;
        Step::Refresh(permit)
    }

    /// A slot for one blocking lookup, held until it ends; `None` (counted) at the bound.
    fn live_slot(&self) -> Option<OwnedSemaphorePermit> {
        let permit = Arc::clone(&self.live).try_acquire_owned().ok();
        if permit.is_none() {
            self.stats.busy.fetch_add(1, Ordering::Relaxed);
        }
        permit
    }

    fn cached(&self, proto: Proto, port: LocalPort) -> Option<Pid> {
        lock(&self.state).ports.get(&(proto, port))?.pid()
    }

    /// Blocking: one owner-table snapshot. A failed read keeps nothing (every lookup misses).
    fn refresh(&self, _slot: OwnedSemaphorePermit) {
        let ports = connection_owners()
            .map(|rows| port_owners(rows, self.own_pid))
            .unwrap_or_default();
        {
            let mut st = lock(&self.state);
            st.ports = ports;
            st.taken = Some(Instant::now());
            st.refreshing = false;
        }
        self.refreshed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Blocking: creation time and image path from one handle; the path is only keyed, never opened.
    fn image_key(&self, pid: Pid, _slot: OwnedSemaphorePermit) -> Option<ExclusionKey> {
        let process = ProcessQuery::open(pid)?;
        let started = process.started_ms()?;
        if let Some(cached) = lock(&self.state).images.get(&(pid, started)) {
            return cached.clone();
        }
        // Invalid UTF-16 or a non-drive path gives no key: not excluded.
        let key = process.image().and_then(|path| key(&path));
        let mut st = lock(&self.state);
        if st.images.len() >= MAX_IMAGES {
            st.images.clear();
        }
        st.images.insert((pid, started), key.clone());
        key
    }

    /// One info line per minute with counts only.
    fn log_stats(&self) {
        let now = Instant::now();
        {
            let mut logged = lock(&self.stats.logged);
            let due = logged.is_none_or(|t| now.duration_since(t) >= STATS_INTERVAL);
            if !due {
                return;
            }
            *logged = Some(now);
        }
        self.flush_stats();
    }

    /// The counts since the last line, now; called at session end so none are lost (SEC-T056 L4).
    pub fn flush_stats(&self) {
        let take = |n: &AtomicU64| n.swap(0, Ordering::Relaxed);
        tracing::info!(
            excluded = take(&self.stats.excluded),
            misses = take(&self.stats.misses),
            timeouts = take(&self.stats.timeouts),
            busy = take(&self.stats.busy),
            "exclusion lookups"
        );
    }
}

/// Port -> owner, without the system PIDs (TIME_WAIT rows are PID 0) and our own process, which never
/// own an app connection and would otherwise mark a reused port as shared.
fn port_owners(
    rows: Vec<(Proto, LocalPort, Pid)>,
    own_pid: Pid,
) -> HashMap<(Proto, LocalPort), Owner> {
    let mut ports = HashMap::with_capacity(rows.len());
    let apps = rows
        .into_iter()
        .filter(|&(_, _, pid)| pid != own_pid && !SYSTEM_PIDS.contains(&pid));
    for (proto, port, pid) in apps {
        ports
            .entry((proto, port))
            .and_modify(|owner| {
                if !matches!(owner, Owner::One(p) if *p == pid) {
                    *owner = Owner::Shared;
                }
            })
            .or_insert(Owner::One(pid));
    }
    ports
}
