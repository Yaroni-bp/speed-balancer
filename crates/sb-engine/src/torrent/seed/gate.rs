//! Seed tick (every status tick): the seed-only guard after librqbit's check, upload accounting,
//! live numbers, and the channel gate (no eligible non-metered channel → pause).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use librqbit::{ManagedTorrent, Session, TorrentStats, TorrentStatsState};
use sb_core::api::{DownloadLive, DownloadState, SeedPauseReason};
use sb_core::peers::{Purpose, eligible};

use super::super::Item;
use super::super::session::handle_for;
use super::watch::Leave;
use crate::engine::Engine;
use crate::store::SeedStamp;

/// Uploaded bytes are saved this often while seeding (and on every state change).
const UPLOAD_SAVE_EVERY: Duration = Duration::from_secs(60);
/// The file watcher runs on every 5th tick (5 s, FR-036 detection ≤ 10 s).
const WATCH_EVERY: u32 = 5;

/// One seeding-session item at this tick.
struct Seen {
    id: String,
    state: DownloadState,
    handle: Arc<ManagedTorrent>,
    stats: TorrentStats,
}

impl Engine {
    pub(in crate::torrent) async fn seed_tick(self: &Arc<Self>) {
        if let Some(session) = self.seed_session_if_running().await {
            for seen in self.seen_items(&session) {
                match seen.state {
                    DownloadState::Checking => self.on_checking(&session, seen).await,
                    _ => self.on_seeding(seen).await,
                }
            }
            self.gate(&session).await;
            let tick = self.torrent.seed.ticks.fetch_add(1, Ordering::Relaxed);
            if tick.is_multiple_of(WATCH_EVERY) {
                self.seed_watch().await;
            }
        }
        self.stop_idle_seed_session().await;
    }

    /// Checking/seeding items; one missing from the session counts as an errored check.
    fn seen_items(&self, session: &Session) -> Vec<Seen> {
        let wanted: Vec<(String, DownloadState, String)> = self
            .torrent
            .items()
            .values()
            .filter(|i| {
                matches!(
                    i.record.state,
                    DownloadState::Checking | DownloadState::Seeding
                )
            })
            .filter_map(|i| {
                let hash = i.record.torrent.as_ref()?.info_hash.clone();
                Some((i.record.id.clone(), i.record.state, hash))
            })
            .collect();
        wanted
            .into_iter()
            .filter_map(|(id, state, hash)| {
                let handle = handle_for(session, &hash)?;
                let stats = handle.stats();
                Some(Seen {
                    id,
                    state,
                    handle,
                    stats,
                })
            })
            .collect()
    }

    /// Seed-only guard: all selected pieces present and nothing changed → unpause, `seeding`;
    /// otherwise (incl. librqbit's error state) → `completed` + `files_changed`.
    async fn on_checking(self: &Arc<Self>, session: &Arc<Session>, seen: Seen) {
        match seen.stats.state {
            TorrentStatsState::Initializing { .. } => {
                self.report_checking(&seen.id, seen.stats.progress_bytes);
                return;
            }
            TorrentStatsState::Error => return self.seed_leave(&seen.id, Leave::CheckFailed).await,
            _ => {}
        }
        let hash = seen.handle.info_hash().as_string();
        let plan = self.torrent.seed.plans.get(&hash);
        let passed = seen.stats.finished && plan.as_ref().is_some_and(|p| !p.changed());
        if !passed || session.unpause(&seen.handle).await.is_err() {
            return self.seed_leave(&seen.id, Leave::CheckFailed).await;
        }
        let stamps: Vec<SeedStamp> = plan
            .iter()
            .flat_map(|p| p.files().iter())
            .filter_map(|f| {
                let index = u32::try_from(f.index).ok()?;
                Some(SeedStamp {
                    index,
                    stamp: f.stamp,
                })
            })
            .collect();
        self.seed_update(&seen.id, |item| {
            item.record.state = DownloadState::Seeding;
            if let Some(t) = item.record.torrent.as_mut() {
                t.seed_wanted = true;
                t.seed_stamps = stamps;
            }
            item.live.uploaded_saved = Some(Instant::now());
        })
        .await;
        tracing::info!(download_id = %seen.id, info_hash = %hash, "seeding");
    }

    /// `checkedBytes` counts the whole torrent in librqbit; shown against `sizeBytes`.
    fn report_checking(&self, id: &str, checked: u64) {
        let live = {
            let mut items = self.torrent.items();
            let Some(item) = items.get_mut(id) else {
                return;
            };
            let size = item.record.size_bytes.unwrap_or(checked);
            item.live.checked_bytes = checked.min(size);
            seed_live(item)
        };
        self.stats.report_download(live);
    }

    /// Upload accounting and live numbers; the total is saved every minute.
    async fn on_seeding(&self, seen: Seen) {
        let now = Instant::now();
        let (live, save) = {
            let mut items = self.torrent.items();
            let Some(item) = items.get_mut(&seen.id) else {
                return;
            };
            account(item, &seen.stats);
            let due = item
                .live
                .uploaded_saved
                .is_none_or(|at| now.duration_since(at) >= UPLOAD_SAVE_EVERY);
            if due {
                item.live.uploaded_saved = Some(now);
            }
            (seed_live(item), due)
        };
        self.stats.report_download(live);
        if save {
            self.seed_update(&seen.id, |_| {}).await;
        }
    }

    /// Schedule closed (`seedPause: schedule`) or no channel for new seed peers (`noChannel`: none in
    /// the eligible set (FR-055) is non-metered) → pause every seeding torrent; back → unpause.
    /// A reason change alone needs no librqbit call. Open `seed` tunnels re-check on the same tick.
    async fn gate(&self, session: &Arc<Session>) {
        let channel_ok = self
            .eligible_channels()
            .iter()
            .any(|c| eligible(c, Purpose::Seed));
        let reason = seed_pause_reason(self.schedule_open(), channel_ok);
        let flips: Vec<(String, String, bool)> = self
            .torrent
            .items()
            .values()
            .filter(|i| i.record.state == DownloadState::Seeding)
            .filter(|i| i.live.seed_pause != reason)
            .filter_map(|i| {
                let hash = i.record.torrent.as_ref()?.info_hash.clone();
                Some((i.record.id.clone(), hash, i.live.seed_pause.is_some()))
            })
            .collect();
        for (id, hash, was_paused) in flips {
            let Some(handle) = handle_for(session, &hash) else {
                continue;
            };
            let applied = match (was_paused, reason.is_some()) {
                (true, false) => session.unpause(&handle).await,
                (false, true) => session.pause(&handle).await,
                _ => Ok(()),
            };
            if applied.is_err() {
                tracing::warn!(download_id = %id, "seed gate not applied");
                continue;
            }
            self.seed_update(&id, |item| item.live.seed_pause = reason)
                .await;
        }
        self.recheck_seed_tunnels().await;
    }
}

/// librqbit's per-run counter restarts at 0 after a pause, so only its growth is added.
fn account(item: &mut Item, stats: &TorrentStats) {
    let run = stats.uploaded_bytes;
    let seen = item.live.uploaded_seen;
    let delta = if run >= seen { run - seen } else { run };
    item.live.uploaded_seen = run;
    if let Some(t) = item.record.torrent.as_mut() {
        t.uploaded_bytes = t.uploaded_bytes.saturating_add(delta);
    }
    let live = stats.live.as_ref();
    item.live.up_bps = live.map_or(0, |l| l.upload_speed.as_bytes());
    let peers = live.map(|l| &l.snapshot.peer_stats);
    item.live.peers = peers.map_or(0, |p| p.live);
    item.live.seeds = peers.map_or(0, |p| p.live_seeders);
}

/// Live numbers of a checking or seeding item (no download, no per-channel split).
fn seed_live(item: &Item) -> DownloadLive {
    let checking = item.record.state == DownloadState::Checking;
    let size = item.record.size_bytes.unwrap_or(0);
    DownloadLive {
        id: item.record.id.clone(),
        bps: 0,
        done_bytes: if checking {
            item.live.checked_bytes
        } else {
            size
        },
        eta_sec: None,
        channels: Vec::new(),
        peers: Some(item.live.peers),
        seeds: Some(item.live.seeds),
        up_bps: (!checking).then_some(item.live.up_bps),
        checked_bytes: checking.then_some(item.live.checked_bytes),
    }
}

/// Why a seeding torrent uploads nothing: the closed schedule first, then no eligible channel.
fn seed_pause_reason(schedule_open: bool, channel_ok: bool) -> Option<SeedPauseReason> {
    if !schedule_open {
        Some(SeedPauseReason::Schedule)
    } else if !channel_ok {
        Some(SeedPauseReason::NoChannel)
    } else {
        None
    }
}
