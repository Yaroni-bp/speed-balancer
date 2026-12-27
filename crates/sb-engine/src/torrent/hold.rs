//! FR-059 for torrents: a downloading torrent whose channels are all capped (or `Invalid`) →
//! `waiting`/`dataCap`, paused in librqbit with its pieces kept; released only by the cap pass.

use sb_core::api::{ChannelId, DownloadState, WaitReason};

use super::control::run_torrent;
use crate::engine::Engine;
use crate::http;
use crate::queue::is_cap_wait;
use crate::store::DownloadRecord;

/// One torrent the cap pass looks at, read under the items lock.
struct Candidate {
    id: String,
    hash: String,
    channels: Vec<ChannelId>,
    start_now: bool,
    /// `downloading` (cap hold candidate); otherwise a `dataCap` wait (release candidate).
    downloading: bool,
}

impl Engine {
    /// Called only from `apply_cap_holds`. Acts on transitions only, so a torrent that stays
    /// held is not saved or emitted again on the next tick.
    pub(crate) async fn torrent_cap_holds(&self) {
        for c in self.cap_candidates() {
            let capped = http::all_capped(self, &c.channels);
            if c.downloading && capped {
                self.torrent_cap_hold(&c).await;
            } else if !c.downloading && !capped {
                self.torrent_cap_release(&c).await;
            }
        }
    }

    /// `downloading` torrents ("Start now" ones too) and `dataCap` waits; nothing else.
    fn cap_candidates(&self) -> Vec<Candidate> {
        self.torrent
            .items()
            .values()
            .filter_map(|i| {
                let downloading = i.record.state == DownloadState::Downloading;
                if !downloading && !is_cap_wait(&i.record) {
                    return None;
                }
                Some(Candidate {
                    id: i.record.id.clone(),
                    hash: i.record.torrent.as_ref()?.info_hash.clone(),
                    channels: i.record.channel_ids.clone(),
                    start_now: i.record.start_now,
                    downloading,
                })
            })
            .collect()
    }

    async fn torrent_cap_hold(&self, c: &Candidate) {
        let to = (DownloadState::Waiting, WaitReason::DataCap);
        let downloading = |r: &mut DownloadRecord| r.state == DownloadState::Downloading;
        let Some(record) = self.set_state_if(&c.id, to, downloading) else {
            return;
        };
        tracing::info!(download_id = %c.id, "torrent held: every channel capped");
        self.save_and_emit(&record).await;
        self.follow_state(c).await;
    }

    /// Back to `downloading`, or to the schedule's `waiting` while the schedule holds the item.
    async fn torrent_cap_release(&self, c: &Candidate) {
        let target = if self.schedule_holds(c.start_now) {
            DownloadState::Waiting
        } else {
            DownloadState::Downloading
        };
        let to = (target, WaitReason::Schedule);
        let released = self.set_state_if(&c.id, to, |r| is_cap_wait(r));
        let Some(record) = released else {
            return;
        };
        tracing::info!(download_id = %c.id, "torrent cap wait released");
        self.save_and_emit(&record).await;
        self.follow_state(c).await;
    }

    /// librqbit follows the record's state now (a user action that landed meanwhile wins). With
    /// no session yet, `reconcile_torrents` applies the stored state when it starts.
    async fn follow_state(&self, c: &Candidate) {
        let _swap = self.torrent.swap.read().await;
        let Some(session) = self.torrent_session_if_running().await else {
            return;
        };
        let state = self.torrent.items().get(&c.id).map(|i| i.record.state);
        let run = state == Some(DownloadState::Downloading);
        if run_torrent(&session, &c.hash, run).await.is_err() {
            tracing::warn!(download_id = %c.id, "cap hold not applied");
        }
    }

    /// Whether librqbit holds this torrent paused; `None` when it is not in the download session.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn testkit_torrent_paused(&self, info_hash: &str) -> Option<bool> {
        let session = self.torrent_session_if_running().await?;
        super::session::handle_for(&session, info_hash).map(|h| h.is_paused())
    }
}
