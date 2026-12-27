//! The one constructor of a new download record: shared defaults here, kind-specific fields
//! (validators, `fromBrowser`, the torrent part) set by the HTTP builder below or `torrent::add`.

use std::path::PathBuf;

use sb_core::api::{ChannelId, DownloadAddReq, DownloadKind, DownloadState};

use crate::engine::now_ms;
use crate::http::Probed;
use crate::store::{DownloadRecord, STORE_VERSION};

/// What every new item states about itself.
pub(crate) struct NewItem {
    pub id: String,
    pub kind: DownloadKind,
    pub url: String,
    pub file_name: String,
    pub save_dir: String,
    pub part_path: String,
    pub size_bytes: Option<u64>,
    pub channel_ids: Vec<ChannelId>,
    pub state: DownloadState,
}

/// A record added now: nothing done, no notice or error, no category yet.
pub(crate) fn new_record(item: NewItem) -> DownloadRecord {
    DownloadRecord {
        version: STORE_VERSION,
        id: item.id,
        kind: item.kind,
        url: item.url,
        final_url: None,
        file_name: item.file_name,
        save_dir: item.save_dir,
        part_path: item.part_path,
        size_bytes: item.size_bytes,
        validators: Default::default(),
        state: item.state,
        done_ranges: Vec::new(),
        channel_ids: item.channel_ids,
        single_channel_reason: None,
        notice: None,
        error: None,
        torrent: None,
        added_at: now_ms(),
        completed_at: None,
        file_id: None,
        wait_reason: None,
        start_now: false,
        from_browser: false,
        category: None,
        mirrors: Vec::new(),
    }
}

/// A queued record; `reserved` = the free file name and its created part path.
pub(super) fn new_http_record(
    id: String,
    probed: &Probed,
    req: DownloadAddReq,
    reserved: (String, PathBuf),
) -> DownloadRecord {
    let (name, part) = reserved;
    let item = NewItem {
        id,
        kind: DownloadKind::Http,
        url: probed.url.to_string(),
        file_name: name,
        save_dir: req.save_dir,
        part_path: part.to_string_lossy().into_owned(),
        size_bytes: probed.size,
        channel_ids: req.channel_ids,
        state: DownloadState::Queued,
    };
    DownloadRecord {
        final_url: Some(probed.final_url.to_string()),
        validators: probed.validators.clone(),
        from_browser: probed.ctx.handoff().is_some(),
        ..new_record(item)
    }
}
