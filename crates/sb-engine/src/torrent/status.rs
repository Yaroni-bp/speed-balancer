//! Status mapping (1 s): librqbit stats → item state, peers/seeds, "looking for peers", live numbers;
//! completion → Mark-of-the-Web on every selected file, then release from librqbit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use librqbit::{ManagedTorrent, Session, TorrentStats, TorrentStatsState};
use sb_core::api::{
    AppError, ChannelId, ChannelShare, DownloadKind, DownloadLive, DownloadState, DownloadSummary,
    ErrorCode, TorrentInfo,
};
use tokio::time::MissedTickBehavior;

use super::Item;
use super::session::handle_for;
use crate::engine::{Engine, now_ms};
use crate::net::lock;
use crate::platform::EngineEvent;

/// No peer for this long → `lookingForPeers: true` (state stays `downloading`).
pub const NO_PEERS_FOR: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_secs(1);

/// Per channel: torrent bytes/s in the last tick and total tunnel rx so far.
type Rates = HashMap<ChannelId, (u64, u64)>;

/// What one tick knows about all torrents together.
struct Tick<'a> {
    /// Torrents moving bytes right now.
    transferring: usize,
    rates: &'a Rates,
}

pub fn looking_for_peers(peers: u32, last_peer: Instant, now: Instant) -> bool {
    peers == 0 && now.saturating_duration_since(last_peer) >= NO_PEERS_FOR
}

/// The proxy cannot tell torrents apart: a torrent gets a channel split only while it is the
/// only one transferring; otherwise the list is empty (no estimated numbers).
pub fn channel_split(transferring: usize, rates: &[(ChannelId, u64, u64)]) -> Vec<ChannelShare> {
    if transferring != 1 {
        return Vec::new();
    }
    let total: u64 = rates.iter().map(|(_, bps, _)| bps).sum();
    rates
        .iter()
        .map(|(id, bps, rx_bytes)| ChannelShare {
            id: id.clone(),
            bps: *bps,
            share: if total == 0 {
                0.0
            } else {
                *bps as f64 / total as f64
            },
            rx_bytes: *rx_bytes,
        })
        .collect()
}

fn done_bytes(item: &Item) -> u64 {
    let r = &item.record;
    match r.state {
        DownloadState::Completed | DownloadState::Seeding => {
            r.size_bytes.unwrap_or(item.live.done_bytes)
        }
        DownloadState::Checking => item.live.checked_bytes,
        _ => item.live.done_bytes,
    }
}

pub(super) fn summary(item: &Item) -> DownloadSummary {
    let r = &item.record;
    let seed_pause = item
        .live
        .seed_pause
        .filter(|_| r.state == DownloadState::Seeding);
    DownloadSummary {
        id: r.id.clone(),
        kind: DownloadKind::Torrent,
        name: r.file_name.clone(),
        save_dir: r.save_dir.clone(),
        size_bytes: r.size_bytes,
        done_bytes: done_bytes(item),
        state: r.state,
        channel_ids: r.channel_ids.clone(),
        single_channel_reason: None,
        notice: r.notice,
        error: r.error.clone(),
        torrent: r.torrent.as_ref().map(|t| TorrentInfo {
            info_hash: t.info_hash.clone(),
            peers: item.live.peers,
            seeds: item.live.seeds,
            looking_for_peers: item.live.looking,
            uploaded_bytes: t.uploaded_bytes,
            seed_wanted: t.seed_wanted,
            seed_pause,
        }),
        added_at: r.added_at,
        completed_at: r.completed_at,
        wait_reason: r.wait_reason,
        start_now: r.start_now,
        from_browser: r.from_browser,
        category: r.category(),
        mirrors: Vec::new(),
    }
}

pub(super) fn live_bps(stats: &TorrentStats) -> u64 {
    stats.live.as_ref().map_or(0, |l| {
        l.download_speed.as_bytes() + l.upload_speed.as_bytes()
    })
}

pub(super) async fn run_monitor(engine: Arc<Engine>) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_rx: HashMap<ChannelId, u64> = HashMap::new();
    loop {
        interval.tick().await;
        let _swap = engine.torrent.swap.read().await;
        let rates = engine.channel_rates(&mut last_rx);
        if let Some(session) = engine.torrent_session_if_running().await {
            engine.torrent_tick(&session, &rates).await;
        }
        engine.seed_tick().await;
    }
}

impl Engine {
    /// Tunnel rx deltas per channel since the last tick; also the picker's speed input.
    fn channel_rates(&self, last_rx: &mut HashMap<ChannelId, u64>) -> Rates {
        let mut rates = Rates::new();
        for (id, tally) in self.socks.tunnels.snapshot() {
            let previous = last_rx
                .insert(id.clone(), tally.rx_bytes)
                .unwrap_or(tally.rx_bytes);
            // TICK is one second, so the delta is bytes per second.
            let bps = tally.rx_bytes.saturating_sub(previous);
            rates.insert(id, (bps, tally.rx_bytes));
        }
        *lock(&self.torrent.speeds) = rates
            .iter()
            .map(|(id, (bps, _))| (id.clone(), *bps))
            .collect();
        rates
    }

    /// The session is being replaced: downloading items keep their state, show 0 B/s and no peers,
    /// and their no-peers clock starts again.
    pub(super) fn torrents_idle(&self) {
        let rates = Rates::new();
        let tick = Tick {
            transferring: 0,
            rates: &rates,
        };
        let idle: Vec<DownloadLive> = self
            .torrent
            .items()
            .values_mut()
            .filter(|i| i.record.state == DownloadState::Downloading)
            .map(|item| {
                item.live.bps = 0;
                item.live.eta_sec = None;
                item.live.peers = 0;
                item.live.seeds = 0;
                item.live.looking = false;
                item.live.last_peer = Some(Instant::now());
                live_numbers(item, &tick)
            })
            .collect();
        for live in idle {
            let id = live.id.clone();
            self.stats.report_download(live);
            self.emit_torrent(&id);
        }
    }

    async fn torrent_tick(self: &Arc<Self>, session: &Session, rates: &Rates) {
        let hashes: Vec<(String, String)> = self
            .torrent
            .items()
            .values()
            .filter_map(|i| {
                Some((
                    i.record.id.clone(),
                    i.record.torrent.as_ref()?.info_hash.clone(),
                ))
            })
            .collect();
        let observed: Vec<(String, TorrentStats, Arc<ManagedTorrent>)> = hashes
            .into_iter()
            .filter_map(|(id, hash)| handle_for(session, &hash).map(|h| (id, h.stats(), h)))
            .collect();
        let tick = Tick {
            transferring: observed.iter().filter(|(_, s, _)| live_bps(s) > 0).count(),
            rates,
        };
        self.torrent
            .transferring
            .store(tick.transferring, Ordering::Relaxed);
        for (id, stats, handle) in observed {
            if self.apply_stats(&id, &stats, &tick) {
                self.finish_torrent(&id, session, &handle).await;
            }
        }
    }

    /// Updates one item from librqbit; emits on state/looking changes. `true` = just finished.
    fn apply_stats(&self, id: &str, stats: &TorrentStats, tick: &Tick<'_>) -> bool {
        let now = Instant::now();
        let (changed, finished, live) = {
            let mut items = self.torrent.items();
            let Some(item) = items.get_mut(id) else {
                return false;
            };
            let before = summary(item);
            observe(item, stats, now);
            let finished = item.record.state == DownloadState::Downloading && stats.finished;
            let live = moving(item.record.state).then(|| live_numbers(item, tick));
            (summary(item) != before, finished, live)
        };
        match live {
            Some(live) => self.stats.report_download(live),
            None => self.stats.clear_download(id),
        }
        if changed {
            self.emit_torrent(id);
        }
        finished
    }

    pub(super) fn emit_torrent(&self, id: &str) {
        let summary = self.torrent.items().get(id).map(summary);
        if let Some(summary) = summary {
            self.emit(EngineEvent::DownloadChanged(summary));
        }
    }

    /// Mark-of-the-Web on every selected file, then the torrent leaves librqbit (`release`) even
    /// with `keepSeeding`; seeding then re-checks the files in the lock-free seeding session.
    async fn finish_torrent(
        self: &Arc<Self>,
        id: &str,
        session: &Session,
        handle: &Arc<ManagedTorrent>,
    ) {
        let paths = self.selected_paths(id, handle);
        self.mark_files(paths).await;
        self.release_torrent(session, handle).await;
        let keep = self.settings().keep_seeding;
        if let Some(t) = self
            .torrent
            .items()
            .get_mut(id)
            .and_then(|i| i.record.torrent.as_mut())
        {
            t.seed_wanted = keep;
        }
        self.complete_item(id, Some(now_ms())).await;
        if keep {
            let engine = self.clone();
            let id = id.to_owned();
            tokio::spawn(async move { engine.seed_auto(&id).await });
        }
    }

    /// Test door: runs the completion step on a torrent that has not downloaded anything.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn torrent_finish_now(self: &Arc<Self>, id: &str) -> Result<(), AppError> {
        let not_found = || AppError::new(ErrorCode::NotFound);
        let hash = self
            .torrent_record(id)
            .await
            .and_then(|r| r.torrent)
            .ok_or_else(not_found)?;
        let session = self.torrent_session().await?;
        let handle = handle_for(&session, &hash.info_hash).ok_or_else(not_found)?;
        self.finish_torrent(id, &session, &handle).await;
        Ok(())
    }

    /// Whether librqbit still has this item (finished ones are released).
    #[cfg(any(test, feature = "testkit"))]
    pub async fn torrent_in_session(&self, info_hash: &str) -> bool {
        let session = self.torrent_session_if_running().await;
        session.is_some_and(|s| handle_for(&s, info_hash).is_some())
    }

    /// `<output folder>/<relative path>` of each selected, non-padding file.
    fn selected_paths(&self, id: &str, handle: &ManagedTorrent) -> Vec<PathBuf> {
        let Some(metadata) = handle.metadata.load_full() else {
            return Vec::new();
        };
        let items = self.torrent.items();
        let Some(record) = items.get(id).map(|i| &i.record) else {
            return Vec::new();
        };
        let Some(torrent) = record.torrent.as_ref() else {
            return Vec::new();
        };
        let output = PathBuf::from(&record.part_path);
        torrent
            .file_indexes
            .iter()
            .filter_map(|&i| metadata.file_infos.get(usize::try_from(i).ok()?))
            .filter(|f| !f.attrs.padding)
            .map(|f| output.join(&f.relative_filename))
            .collect()
    }

    async fn mark_files(&self, paths: Vec<PathBuf>) {
        let shell = self.platform.shell.clone();
        let mark = move || {
            for path in paths {
                if let Err(e) = shell.mark_of_the_web(&path) {
                    tracing::warn!(kind = ?e.kind(), "mark-of-the-web failed");
                }
            }
        };
        if tokio::task::spawn_blocking(mark).await.is_err() {
            tracing::warn!("mark-of-the-web task failed");
        }
    }
}

fn moving(state: DownloadState) -> bool {
    matches!(state, DownloadState::Downloading | DownloadState::Seeding)
}

/// Copies librqbit numbers into the item; librqbit errors become `error` (text never shown).
fn observe(item: &mut Item, stats: &TorrentStats, now: Instant) {
    let live = &mut item.live;
    let peer_stats = stats.live.as_ref().map(|l| &l.snapshot.peer_stats);
    live.peers = peer_stats.map_or(0, |p| p.live);
    live.seeds = peer_stats.map_or(0, |p| p.live_seeders);
    live.done_bytes = stats.progress_bytes;
    live.bps = stats
        .live
        .as_ref()
        .map_or(0, |l| l.download_speed.as_bytes());
    let remaining = stats.total_bytes.saturating_sub(stats.progress_bytes);
    live.eta_sec = (live.bps > 0).then(|| remaining / live.bps);
    let last_peer = *live.last_peer.get_or_insert(now);
    if live.peers > 0 {
        live.last_peer = Some(now);
    }
    let downloading = item.record.state == DownloadState::Downloading;
    live.looking = downloading && looking_for_peers(live.peers, last_peer, now);
    if matches!(stats.state, TorrentStatsState::Error) && moving(item.record.state) {
        item.record.state = DownloadState::Error;
        item.record.error = Some(AppError::new(ErrorCode::Internal));
    }
}

fn live_numbers(item: &Item, tick: &Tick<'_>) -> DownloadLive {
    let mut split: Vec<(ChannelId, u64, u64)> = tick
        .rates
        .iter()
        .map(|(id, (bps, rx))| {
            let base = item.live.baseline.get(id).copied().unwrap_or(0);
            (id.clone(), *bps, rx.saturating_sub(base))
        })
        .collect();
    split.sort_by(|a, b| a.0.cmp(&b.0));
    let mine = if item.live.bps > 0 {
        tick.transferring
    } else {
        0
    };
    DownloadLive {
        id: item.record.id.clone(),
        bps: item.live.bps,
        done_bytes: item.live.done_bytes,
        eta_sec: item.live.eta_sec,
        channels: channel_split(mine, &split),
        peers: Some(item.live.peers),
        seeds: Some(item.live.seeds),
        up_bps: None,
        checked_bytes: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_for_peers_only_after_60s_without_any() {
        let start = Instant::now();
        assert!(!looking_for_peers(
            0,
            start,
            start + Duration::from_secs(59)
        ));
        assert!(looking_for_peers(0, start, start + NO_PEERS_FOR));
        assert!(!looking_for_peers(
            3,
            start,
            start + Duration::from_secs(600)
        ));
    }

    #[test]
    fn channel_split_is_empty_unless_exactly_one_torrent_transfers() {
        let rates = vec![
            ("{a}".to_owned(), 300, 3_000),
            ("{b}".to_owned(), 100, 1_000),
        ];
        let one = channel_split(1, &rates);
        assert_eq!(one.len(), 2);
        assert!((one[0].share - 0.75).abs() < 1e-9);
        assert_eq!(one[1].rx_bytes, 1_000);
        assert!(channel_split(2, &rates).is_empty());
        assert!(channel_split(0, &rates).is_empty());
    }
}
