//! Torrent metadata check: every path component through `names` before anything touches disk,
//! trackers filtered (D10), and the `.torrent` rebuilt so librqbit only ever sees the checked form.

use librqbit::{FileDetails, ValidatedTorrentMetaV1Info, torrent_from_bytes};
use sb_core::api::{AppError, Categories, CategoryId, ErrorCode, TorrentFileEntry};
use sb_core::category::classify;
use sb_core::names::check_relative_path;

use super::trackers::{filter_trackers, rebuild_torrent};

/// A `.torrent` that passed every check; `torrent_bytes` is the rebuilt file librqbit gets.
#[derive(Clone, PartialEq, Eq)]
pub struct InspectedTorrent {
    /// 40 lowercase hex chars.
    pub info_hash: String,
    pub name: String,
    /// Sum of the listed (non-padding) files.
    pub size_bytes: u64,
    pub files: Vec<TorrentFileEntry>,
    /// The `files` dict form; where files land is decided by `layout`.
    pub multi_file: bool,
    pub torrent_bytes: Vec<u8>,
}

/// Leaves out the file list and bytes (file names are untrusted remote data).
impl std::fmt::Debug for InspectedTorrent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InspectedTorrent")
            .field("info_hash", &self.info_hash)
            .finish_non_exhaustive()
    }
}

impl InspectedTorrent {
    /// The category of the largest file passing `selected` (ties: lowest index; SPEC §8).
    pub fn category(&self, lists: &Categories, selected: impl Fn(u32) -> bool) -> CategoryId {
        let mut largest: Option<&TorrentFileEntry> = None;
        for file in self.files.iter().filter(|f| selected(f.index)) {
            let wins = largest.is_none_or(|l| {
                file.size_bytes > l.size_bytes
                    || (file.size_bytes == l.size_bytes && file.index < l.index)
            });
            if wins {
                largest = Some(file);
            }
        }
        largest.map_or(CategoryId::Other, |f| classify(&f.path, lists))
    }
}

fn reject() -> AppError {
    AppError::new(ErrorCode::InvalidTorrent)
}

/// Parses and checks `.torrent` bytes. Any rejected path component → `invalid_torrent`.
pub fn inspect_bytes(bytes: &[u8]) -> Result<InspectedTorrent, AppError> {
    let meta = torrent_from_bytes(bytes).map_err(|_| reject())?;
    let announce = meta
        .iter_announce()
        .filter_map(|t| std::str::from_utf8(t.as_ref()).ok());
    let trackers = filter_trackers(announce);
    let info_hash = meta.info_hash.as_string();
    let torrent_bytes = rebuild_torrent(&trackers, meta.info.raw_bytes.as_ref());
    let info = meta.info.data.validate().map_err(|_| reject())?;
    let multi_file = info.info().files.is_some();
    let name = checked_name(&info, multi_file)?;
    let files = checked_files(&info)?;
    let size_bytes = files.iter().map(|f| f.size_bytes).sum();
    Ok(InspectedTorrent {
        info_hash,
        name,
        size_bytes,
        files,
        multi_file,
        torrent_bytes,
    })
}

/// The folder name of a multi-file torrent must be one safe component; for a single file the
/// name is the file itself (checked with the files).
fn checked_name<B: AsRef<[u8]>>(
    info: &ValidatedTorrentMetaV1Info<B>,
    multi_file: bool,
) -> Result<String, AppError> {
    let name = info.name().map(|n| n.into_owned()).unwrap_or_default();
    if multi_file {
        let checked = check_relative_path(&name)?;
        if checked.components().count() != 1 {
            return Err(reject());
        }
    }
    Ok(name)
}

/// Non-padding files with their librqbit index and `a/b/c` path, each component checked.
fn checked_files<B: AsRef<[u8]>>(
    info: &ValidatedTorrentMetaV1Info<B>,
) -> Result<Vec<TorrentFileEntry>, AppError> {
    let mut files = Vec::new();
    for (index, details) in info.iter_file_details().enumerate() {
        if details.attrs().padding {
            continue;
        }
        let path = checked_path(&details)?;
        let index = u32::try_from(index).map_err(|_| reject())?;
        files.push(TorrentFileEntry {
            index,
            path,
            size_bytes: details.len,
        });
    }
    if files.is_empty() {
        return Err(reject());
    }
    Ok(files)
}

/// The decoded components are exactly what librqbit joins into the on-disk path.
fn checked_path<B: AsRef<[u8]>>(details: &FileDetails<'_, B>) -> Result<String, AppError> {
    let parts = details.filename.to_vec();
    if parts.iter().any(|p| p.contains(['/', '\\'])) {
        return Err(reject());
    }
    let path = parts.join("/");
    check_relative_path(&path)?;
    Ok(path)
}
