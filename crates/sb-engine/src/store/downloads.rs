use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

use sb_core::api::{
    AppError, Categories, CategoryId, ChannelId, DownloadId, DownloadKind, DownloadNotice,
    DownloadState, MirrorSkipReason, MirrorStatus, SingleChannelReason, WaitReason,
};
use sb_core::category::classify;
use sb_core::resume::Validators;
use sb_core::seed::Stamp;
use serde::{Deserialize, Serialize};
use url::Url;

use super::{STORE_VERSION, StoreFile};
use crate::ids::is_uuid;
use crate::platform::FileId;

const JSON_EXT: &str = "json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidatorsRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
}

impl ValidatorsRecord {
    /// The resume validators, with the size kept on the record.
    pub fn to_validators(&self, size: Option<u64>) -> Validators {
        Validators {
            etag: self.etag.clone(),
            last_modified: self.last_modified.clone(),
            size,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TorrentRecord {
    pub info_hash: String,
    pub file_indexes: Vec<u32>,
    /// Uploaded across app runs (v2; v1 files load as 0).
    #[serde(default)]
    pub uploaded_bytes: u64,
    /// The item should seed; survives restart (v2).
    #[serde(default)]
    pub seed_wanted: bool,
    /// Stamps of the files the last passed seeding check read (v2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_stamps: Vec<SeedStamp>,
}

/// One checked file of a seeding torrent: its librqbit index and what it looked like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeedStamp {
    pub index: u32,
    pub stamp: Stamp,
}

/// `downloads/<id>.json` (ARCHITECTURE §6). `url` is local only: never logged, never in errors.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadRecord {
    pub version: u32,
    pub id: DownloadId,
    pub kind: DownloadKind,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_url: Option<String>,
    pub file_name: String,
    pub save_dir: String,
    pub part_path: String,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub validators: ValidatorsRecord,
    pub state: DownloadState,
    /// Half-open `[start, end)` byte ranges already on disk.
    pub done_ranges: Vec<[u64; 2]>,
    pub channel_ids: Vec<ChannelId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_channel_reason: Option<SingleChannelReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<DownloadNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AppError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<TorrentRecord>,
    pub added_at: i64,
    #[serde(default)]
    pub completed_at: Option<i64>,
    /// The finished file's identity; delete and open act only on a file that still matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    /// v2 fields below default so v1 files load unchanged (`version` stays 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<WaitReason>,
    #[serde(default)]
    pub start_now: bool,
    #[serde(default)]
    pub from_browser: bool,
    /// v4: `None` = a record older than v4 (kept distinct from `other`, ARCHITECTURE §16.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<CategoryId>,
    /// FR-077: kept while the switch is off; older records have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<MirrorRecord>,
}

/// An extra link to the same file. No `Debug`: the URL is local only, like the main one.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MirrorRecord {
    pub url: String,
    /// Its own, from the first accepted probe.
    #[serde(default)]
    pub validators: ValidatorsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<MirrorSkipReason>,
}

impl MirrorRecord {
    fn status(&self) -> MirrorStatus {
        let url = Url::parse(&self.url).ok();
        let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
        MirrorStatus {
            host: host.to_owned(),
            skip: self.skip,
        }
    }

    /// `changed` stays for good: the mirror may hold another version of the file. True when it is new.
    fn note(&mut self, skip: Option<MirrorSkipReason>) -> bool {
        if self.skip == Some(MirrorSkipReason::Changed) || self.skip == skip {
            return false;
        }
        self.skip = skip;
        true
    }
}

/// Leaves out the URLs (they may carry tokens).
impl fmt::Debug for DownloadRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadRecord")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl DownloadRecord {
    /// `DownloadSummary.category`; loaders fill a missing one first (`derive_category`).
    pub fn category(&self) -> CategoryId {
        self.category.unwrap_or(CategoryId::Other)
    }

    /// A pre-v4 record gets its category from its name with the current lists; it is written on
    /// the record's next save. A stored category is never re-classified.
    pub fn derive_category(&mut self, lists: &Categories) {
        if self.category.is_none() {
            self.category = Some(classify(&self.file_name, lists));
        }
    }

    /// Links checked by `sb_core::input::check_mirrors`.
    pub(crate) fn set_mirrors(&mut self, urls: &[Url]) {
        let records = urls.iter().map(|url| MirrorRecord {
            url: url.to_string(),
            validators: ValidatorsRecord::default(),
            skip: None,
        });
        self.mirrors = records.collect();
    }

    /// `DownloadSummary.mirrors`: hosts only.
    pub(crate) fn mirror_statuses(&self) -> Vec<MirrorStatus> {
        self.mirrors.iter().map(MirrorRecord::status).collect()
    }

    /// A run starts: every note except `changed` gives way to `skip`, the same for all.
    pub(crate) fn reset_mirrors(&mut self, skip: Option<MirrorSkipReason>) {
        for mirror in &mut self.mirrors {
            mirror.note(skip);
        }
    }

    /// Notes by mirror index; true when one of them is new.
    pub(crate) fn note_mirrors(
        &mut self,
        notes: &BTreeMap<usize, Option<MirrorSkipReason>>,
    ) -> bool {
        let mut changed = false;
        for (index, skip) in notes {
            if let Some(mirror) = self.mirrors.get_mut(*index) {
                changed |= mirror.note(*skip);
            }
        }
        changed
    }
}

impl StoreFile for DownloadRecord {
    fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
            && is_uuid(&self.id)
            && self.done_ranges.iter().all(|[start, end]| start < end)
    }
}

/// Every `<uuid>.json` in `dir` whose content matches its name; others are skipped.
pub(super) fn load_all(
    dir: &Path,
    load: fn(&Path) -> Option<DownloadRecord>,
) -> Vec<DownloadRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter_map(|path| record_id(&path).map(|id| (path, id)))
        .filter_map(|(path, id)| load(&path).filter(|r| r.id == id))
        .collect()
}

fn record_id(path: &Path) -> Option<String> {
    if path.extension().and_then(|e| e.to_str()) != Some(JSON_EXT) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    is_uuid(stem).then(|| stem.to_owned())
}
