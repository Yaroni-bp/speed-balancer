//! Torrent drawer data: the checked file list with `selected`, per-file progress, peers per channel.

use std::collections::HashSet;

use sb_core::api::{
    ChannelPeers, DownloadDetails, DownloadFocusLive, DownloadSource, TorrentFileDetail,
};

use crate::engine::Engine;
use crate::store::DownloadRecord;

/// Files come from the live metadata or the released `sb-<hash>.torrent`; none without either.
pub(super) async fn details(engine: &Engine, record: &DownloadRecord) -> DownloadDetails {
    let torrent = record.torrent.as_ref();
    let info_hash = torrent.map(|t| t.info_hash.clone()).unwrap_or_default();
    // A set: `Vec::contains` per file would be quadratic on a 10 000-file torrent.
    let selected: HashSet<u32> = torrent
        .map(|t| t.file_indexes.iter().copied().collect())
        .unwrap_or_default();
    let listed = engine.torrent_files(record).await;
    let files = listed
        .map(|t| t.files)
        .unwrap_or_default()
        .into_iter()
        .map(|f| TorrentFileDetail {
            selected: selected.contains(&f.index),
            index: f.index,
            path: f.path,
            size_bytes: f.size_bytes,
        })
        .collect();
    DownloadDetails {
        id: record.id.clone(),
        source: DownloadSource::Torrent { info_hash },
        files: Some(files),
        done_ranges: None,
    }
}

/// Peers per channel only while this is the one torrent transferring (the proxy can't tell
/// torrents apart); file progress is null once it left the session finished.
pub(super) async fn focus(engine: &Engine, record: &DownloadRecord) -> DownloadFocusLive {
    let progress = engine.torrent_progress(record).await;
    let alone = progress.as_ref().is_some_and(|p| p.alone);
    DownloadFocusLive {
        id: record.id.clone(),
        segments: None,
        peers_by_channel: alone.then(|| peers(engine)),
        file_done_bytes: progress.and_then(|p| p.file_done),
    }
}

/// Open SOCKS tunnels per channel, ordered by channel id.
fn peers(engine: &Engine) -> Vec<ChannelPeers> {
    let mut list: Vec<ChannelPeers> = engine
        .socks
        .tunnels
        .snapshot()
        .into_iter()
        .filter(|(_, tally)| tally.open > 0)
        .map(|(id, tally)| ChannelPeers {
            id,
            peers: tally.open,
        })
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}
