//! JSON persistence in the app data dir (ARCHITECTURE §6): `version: 1`, atomic writes, strict parsing;
//! a corrupt file is renamed `<name>.corrupt` and defaults are used; an unreadable one is never
//! overwritten during this run (SEC-T049 M1).

mod caps;
mod channels;
mod downloads;
mod exclusions;
mod settings;
#[cfg(test)]
mod tests;
mod usage;
#[cfg(test)]
mod usage_tests;
#[cfg(test)]
mod v3_tests;

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub use caps::{CapRecord, CapsFile};
pub use channels::{COLOR_SLOTS, CapPref, ChannelPrefs, ChannelsFile};
pub use downloads::{DownloadRecord, SeedStamp, TorrentRecord, ValidatorsRecord};
/// Every store file carries this version (defined in sb-core, next to the `usage.json` shape).
pub use sb_core::usage::STORE_VERSION;
pub use settings::SettingsFile;

pub(crate) use exclusions::{ExclusionsFile, StoredApp};

use crate::error::EngineError;

/// Larger files are treated as corrupt (a download record with many ranges stays far below).
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Most per-adapter records in channels.json and caps.json; far above any real adapter count.
const MAX_RECORDS: usize = 1024;
const SETTINGS_FILE: &str = "settings.json";
const CHANNELS_FILE: &str = "channels.json";
const CAPS_FILE: &str = "caps.json";
const DOWNLOADS_DIR: &str = "downloads";
const CORRUPT_SUFFIX: &str = ".corrupt";

/// A store file: strict serde shape plus version and range checks.
pub trait StoreFile: Serialize + DeserializeOwned + Send + 'static {
    fn is_valid(&self) -> bool;

    /// Per-field fallback for values that must not quarantine the whole file; runs before `is_valid`.
    fn sanitize(&mut self) {}
}

/// Writes `bytes` to `path` so readers see the old or the new content, never a mix:
/// temp file in the same dir → flush to disk → rename over the target.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let result = write_and_rename(&tmp, path, bytes);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_and_rename(tmp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)
}

/// How a store file load ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded<T> {
    Found(T),
    Missing,
    /// Corrupt: moved aside to `<name>.corrupt`.
    Quarantined,
    /// I/O error or too large: left as it is and never overwritten in this run.
    Unreadable,
}

impl<T> Loaded<T> {
    pub fn found(self) -> Option<T> {
        match self {
            Self::Found(value) => Some(value),
            _ => None,
        }
    }

    /// The file existed but its content was lost (quarantined or unreadable).
    pub fn lost(&self) -> bool {
        matches!(self, Self::Quarantined | Self::Unreadable)
    }
}

/// Reads and checks a store file; `None` when missing or corrupt (corrupt ones are moved aside).
fn load_file<T: StoreFile>(path: &Path) -> Option<T> {
    load_checked(path).found()
}

fn load_checked<T: StoreFile>(path: &Path) -> Loaded<T> {
    let bytes = match read_capped(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Missing,
        Err(e) => {
            tracing::warn!(file = %file_label(path), kind = ?e.kind(), "store file unreadable, kept as is");
            return Loaded::Unreadable;
        }
    };
    let parsed = serde_json::from_slice::<T>(&bytes).ok().map(|mut value| {
        value.sanitize();
        value
    });
    match parsed {
        Some(value) if value.is_valid() => Loaded::Found(value),
        _ => {
            quarantine(path);
            Loaded::Quarantined
        }
    }
}

fn read_capped(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too large"));
    }
    Ok(bytes)
}

fn quarantine(path: &Path) {
    let mut target = path.as_os_str().to_owned();
    target.push(CORRUPT_SUFFIX);
    let renamed = fs::rename(path, &target);
    tracing::warn!(file = %file_label(path), moved = renamed.is_ok(), "corrupt store file, defaults used");
}

/// File name only: the data dir sits in the user's profile path.
fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn save_file<T: StoreFile>(path: &Path, value: &T) -> Result<(), EngineError> {
    let bytes =
        serde_json::to_vec_pretty(value).map_err(|_| EngineError::Internal("store serialize"))?;
    atomic_write(path, &bytes)?;
    Ok(())
}

/// Runs blocking file work off the runtime threads.
async fn blocking<R: Send + 'static>(
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, EngineError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| EngineError::Internal("store task failed"))
}

/// Handle to the data dir. Writes are serialized, so two saves of one file never interleave.
pub struct Store {
    dir: PathBuf,
    write_lock: tokio::sync::Mutex<()>,
    /// Files that were unreadable at load: saves to them are refused for this run.
    frozen: Mutex<HashSet<PathBuf>>,
}

impl Store {
    /// Creates the data dir (and `downloads/`) if needed.
    pub async fn open(dir: PathBuf) -> Result<Self, EngineError> {
        let downloads = dir.join(DOWNLOADS_DIR);
        blocking(move || fs::create_dir_all(downloads)).await??;
        Ok(Self {
            dir,
            write_lock: tokio::sync::Mutex::new(()),
            frozen: Mutex::new(HashSet::new()),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    async fn load<T: StoreFile>(&self, path: PathBuf) -> Option<T> {
        self.load_status(path).await.found()
    }

    /// Like `load`; an unreadable file is frozen (never overwritten in this run).
    async fn load_status<T: StoreFile>(&self, path: PathBuf) -> Loaded<T> {
        let target = path.clone();
        let loaded = blocking(move || load_checked::<T>(&target))
            .await
            .unwrap_or(Loaded::Unreadable);
        if matches!(loaded, Loaded::Unreadable) {
            self.frozen_files().insert(path);
        }
        loaded
    }

    fn frozen_files(&self) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
        self.frozen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn save<T: StoreFile + Clone + Sync>(
        &self,
        path: PathBuf,
        value: &T,
    ) -> Result<(), EngineError> {
        if self.frozen_files().contains(&path) {
            tracing::warn!(file = %file_label(&path), "save skipped: the file was unreadable at load");
            return Ok(());
        }
        let _guard = self.write_lock.lock().await;
        let value = value.clone();
        blocking(move || save_file(&path, &value)).await?
    }

    /// Saved settings, or `defaults` (with `sessionWasActive = true`) when missing or corrupt.
    pub async fn load_settings(&self, defaults: &sb_core::api::Settings) -> SettingsFile {
        let path = self.dir.join(SETTINGS_FILE);
        self.load(path)
            .await
            .unwrap_or_else(|| SettingsFile::new(defaults.clone()))
    }

    pub async fn save_settings(&self, file: &SettingsFile) -> Result<(), EngineError> {
        self.save(self.dir.join(SETTINGS_FILE), file).await
    }

    /// channels.json and how its load ended (M1: a lost file makes orphaned caps `Invalid`).
    pub async fn load_channels_status(&self) -> Loaded<ChannelsFile> {
        self.load_status(self.dir.join(CHANNELS_FILE)).await
    }

    pub async fn load_caps(&self) -> Loaded<CapsFile> {
        self.load_status(self.dir.join(CAPS_FILE)).await
    }

    pub async fn save_caps(&self, file: &CapsFile) -> Result<(), EngineError> {
        self.save(self.dir.join(CAPS_FILE), file).await
    }

    pub async fn save_channels(&self, file: &ChannelsFile) -> Result<(), EngineError> {
        self.save(self.dir.join(CHANNELS_FILE), file).await
    }

    /// Every valid download record; corrupt ones are moved aside and skipped.
    pub async fn load_downloads(&self) -> Vec<DownloadRecord> {
        let dir = self.dir.join(DOWNLOADS_DIR);
        blocking(move || downloads::load_all(&dir, load_file))
            .await
            .unwrap_or_default()
    }

    pub async fn save_download(&self, record: &DownloadRecord) -> Result<(), EngineError> {
        let path = self.download_path(&record.id)?;
        self.save(path, record).await
    }

    pub async fn remove_download(&self, id: &str) -> Result<(), EngineError> {
        let path = self.download_path(id)?;
        let _guard = self.write_lock.lock().await;
        match blocking(move || fs::remove_file(path)).await? {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// `downloads/<uuid>.json`; the id must be a UUID so it can never leave the dir.
    fn download_path(&self, id: &str) -> Result<PathBuf, EngineError> {
        if !crate::ids::is_uuid(id) {
            return Err(EngineError::InvalidInput("id"));
        }
        Ok(self.dir.join(DOWNLOADS_DIR).join(format!("{id}.json")))
    }
}
