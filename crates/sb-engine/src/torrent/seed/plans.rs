//! Seed plans (ARCHITECTURE §15.4): what the seeding session may read for one torrent, keyed by
//! info hash and registered before `add_torrent`. Files open read-only with full sharing and
//! their stamps come from that same handle.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use sb_core::names::check_relative_path;
use sb_core::seed::Stamp;

use crate::net::lock;
use crate::platform::NetPlatform;

const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
/// Others may read, write, rename and delete the file while seeding reads it (FR-035).
pub const SEED_SHARE_MODE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// Read access only; on Windows with `SEED_SHARE_MODE`.
pub fn open_for_seed(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(SEED_SHARE_MODE);
    }
    options.open(path)
}

/// Size and last-write time from `File::metadata` (GetFileInformationByHandle on Windows) and the
/// file id from the same handle; never a path stat. Not a regular file → `InvalidInput`.
pub fn stamp_of(file: &File, net: &dyn NetPlatform) -> io::Result<Stamp> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let since = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    let mtime_ns = i64::try_from(since.as_nanos()).map_err(|_| io::ErrorKind::InvalidData)?;
    let id = net.file_id(file)?;
    Ok(Stamp {
        size: meta.len(),
        mtime_ns,
        volume: id.volume,
        index: id.index,
    })
}

/// One file seeding may read: librqbit index, `a/b/c` path from inspect, and its stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFile {
    pub index: usize,
    pub path: String,
    /// A selected file; unselected ones are neighbours sharing a boundary piece.
    pub selected: bool,
    pub stamp: Stamp,
}

/// The files of one seeding torrent; `changed` trips on a stamp or hash mismatch.
#[derive(Debug)]
pub struct SeedPlan {
    info_hash: String,
    output_folder: PathBuf,
    files: Vec<PlanFile>,
    changed: AtomicBool,
    opens: AtomicU64,
    open_now: AtomicU64,
}

impl SeedPlan {
    pub fn new(info_hash: &str, output_folder: PathBuf, files: Vec<PlanFile>) -> Self {
        Self {
            info_hash: info_hash.to_owned(),
            output_folder,
            files,
            changed: AtomicBool::new(false),
            opens: AtomicU64::new(0),
            open_now: AtomicU64::new(0),
        }
    }

    pub fn files(&self) -> &[PlanFile] {
        &self.files
    }

    pub fn file(&self, index: usize) -> Option<&PlanFile> {
        self.files.iter().find(|f| f.index == index)
    }

    pub fn changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed)
    }

    /// One warn line on the first mismatch: info hash + file index, never names or contents.
    pub(crate) fn mark_changed(&self, file: Option<usize>) {
        if !self.changed.swap(true, Ordering::Relaxed) {
            tracing::warn!(info_hash = %self.info_hash, file_index = ?file, "seeding files changed");
        }
    }

    /// Files opened so far (testkit evidence for "one open per piece read").
    pub fn opens(&self) -> u64 {
        self.opens.load(Ordering::Relaxed)
    }

    /// Handles open right now; zero between reads.
    pub fn handles_open(&self) -> u64 {
        self.open_now.load(Ordering::Relaxed)
    }

    /// The path re-checked through `names` and joined under the output folder; `None` = rejected.
    pub(crate) fn path_of(&self, file: &PlanFile) -> Option<PathBuf> {
        let relative = check_relative_path(&file.path).ok()?;
        Some(self.output_folder.join(relative))
    }

    /// Opens a planned file; the handle closes when the returned guard drops.
    pub(crate) fn open(&self, file: &PlanFile) -> io::Result<OpenFile<'_>> {
        let path = self
            .path_of(file)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let handle = open_for_seed(&path)?;
        self.opens.fetch_add(1, Ordering::Relaxed);
        self.open_now.fetch_add(1, Ordering::Relaxed);
        Ok(OpenFile {
            file: handle,
            plan: self,
        })
    }

    /// Whether every planned file still has its stamp (missing or unreadable = changed, which
    /// trips `changed`).
    pub(crate) fn files_unchanged(&self, net: &dyn NetPlatform) -> bool {
        let first_changed = self.files.iter().find(|f| {
            !self
                .open(f)
                .and_then(|open| stamp_of(&open.file, net))
                .is_ok_and(|now| sb_core::seed::stamps_match(&f.stamp, &now))
        });
        if let Some(f) = first_changed {
            self.mark_changed(Some(f.index));
        }
        first_changed.is_none()
    }
}

/// An open planned file; dropping it closes the handle.
pub(crate) struct OpenFile<'a> {
    pub(crate) file: File,
    plan: &'a SeedPlan,
}

impl Drop for OpenFile<'_> {
    fn drop(&mut self) {
        self.plan.open_now.fetch_sub(1, Ordering::Relaxed);
    }
}

/// `info_hash → plan`, shared by the engine and the storage factory.
#[derive(Debug, Default)]
pub struct SeedPlans {
    plans: Mutex<HashMap<String, Arc<SeedPlan>>>,
}

impl SeedPlans {
    pub fn insert(&self, info_hash: &str, plan: Arc<SeedPlan>) {
        lock(&self.plans).insert(info_hash.to_owned(), plan);
    }

    pub fn get(&self, info_hash: &str) -> Option<Arc<SeedPlan>> {
        lock(&self.plans).get(info_hash).cloned()
    }

    pub fn remove(&self, info_hash: &str) {
        lock(&self.plans).remove(info_hash);
    }
}
