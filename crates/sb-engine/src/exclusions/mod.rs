//! L06 per-app exclusions (ARCHITECTURE §16.4): `exclusions.json`, keys in memory, change watch for the
//! System-wide session (T056), "Add app" scan. Paths are logged by file name only.

mod icons;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sb_core::api::{AppError, ExcludedApp, ExclusionPathReq, ExclusionRejectReason};
use sb_core::exclusions::{ExclusionKey, admit, file_name, key, reject_error, validate_path};
use sb_core::handoff::peer::{APP_EXE, HOST_EXE};
use sb_core::netplan::liveness::HELPER_IMAGE;
use tokio::sync::watch;

use crate::engine::Engine;
use crate::error::EngineError;
use crate::platform::AppEntry;
use crate::store::{ExclusionsFile, Store, StoredApp};
use icons::{IconCache, Row};

/// Most entries "Add app" shows.
const MAX_CANDIDATES: usize = 500;

#[derive(Clone)]
struct Entry {
    key: ExclusionKey,
    path: String,
    name: String,
}

impl Entry {
    fn new(key: ExclusionKey, path: String) -> Self {
        let name = file_name(&path).to_owned();
        Self { key, path, name }
    }

    fn row(&self) -> Row {
        self.clone().into_row()
    }

    fn into_row(self) -> Row {
        Row {
            key: self.key,
            path: self.path,
            name: self.name,
        }
    }
}

/// The running exe and the keys of our three exes (string work only, no file access).
#[derive(Default)]
struct OwnExes {
    running: String,
    keys: Vec<ExclusionKey>,
}

impl OwnExes {
    fn detect() -> Self {
        let Some(running) = std::env::current_exe().ok().and_then(path_text) else {
            return Self::default();
        };
        let dir = Path::new(&running).parent().map(Path::to_path_buf);
        let siblings = [APP_EXE, HELPER_IMAGE, HOST_EXE]
            .into_iter()
            .filter_map(|name| dir.as_ref().and_then(|d| path_text(d.join(name))));
        let keys = siblings
            .chain(Some(running.clone()))
            .filter_map(|p| key(&p))
            .collect();
        Self { running, keys }
    }

    /// `validate_path`, then none of our exes; the key of an acceptable path.
    fn check(&self, path: &str) -> Result<ExclusionKey, ExclusionRejectReason> {
        validate_path(path, &self.running)?;
        let key = key(path).ok_or(ExclusionRejectReason::NotLocal)?;
        if self.keys.contains(&key) {
            return Err(ExclusionRejectReason::OwnExe);
        }
        Ok(key)
    }
}

fn path_text(path: PathBuf) -> Option<String> {
    path.into_os_string().into_string().ok()
}

/// Engine handle of the exclusion list. No `Debug`: entries hold full paths (never logged).
pub struct Exclusions {
    /// Serializes add/remove so memory, file and watch change together.
    writer: tokio::sync::Mutex<()>,
    entries: Mutex<Vec<Entry>>,
    keys: watch::Sender<Vec<ExclusionKey>>,
    own: OwnExes,
    icons: IconCache,
}

impl Exclusions {
    /// Loads `exclusions.json` through the store and re-checks every entry. Missing, corrupt or
    /// unreadable → empty; an unreadable file is frozen by the store (SEC-T049 M1).
    pub async fn load(store: &Store) -> Self {
        let stored = store
            .load_exclusions()
            .await
            .found()
            .map(|file| file.apps)
            .unwrap_or_default();
        let own = OwnExes::detect();
        let entries = recheck(&own, stored);
        Self::from_entries(own, entries)
    }

    fn from_entries(own: OwnExes, entries: Vec<Entry>) -> Self {
        let (keys, _) = watch::channel(keys_of(&entries));
        Self {
            writer: tokio::sync::Mutex::new(()),
            entries: Mutex::new(entries),
            keys,
            own,
            icons: IconCache::default(),
        }
    }

    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self) -> Vec<Entry> {
        self.entries().clone()
    }

    /// Saves, then swaps the list in memory and tells the watchers; a failed write changes nothing.
    async fn commit(&self, store: &Store, next: Vec<Entry>) -> Result<(), EngineError> {
        let stored = next
            .iter()
            .map(|e| StoredApp {
                path: e.path.clone(),
                name: e.name.clone(),
            })
            .collect();
        store.save_exclusions(&ExclusionsFile::new(stored)).await?;
        let keys = keys_of(&next);
        *self.entries() = next;
        self.keys.send_replace(keys);
        Ok(())
    }
}

fn keys_of(entries: &[Entry]) -> Vec<ExclusionKey> {
    entries.iter().map(|e| e.key.clone()).collect()
}

/// Load-time filter: the same rules as `exclusion_add`; dropped entries are counted, never logged.
fn recheck(own: &OwnExes, stored: Vec<StoredApp>) -> Vec<Entry> {
    let total = stored.len();
    let mut entries = Vec::new();
    let mut keys = Vec::new();
    for app in stored {
        let Ok(key) = own.check(&app.path) else {
            continue;
        };
        if admit(&keys, &key).is_ok() {
            keys.push(key.clone());
            entries.push(Entry::new(key, app.path));
        }
    }
    let dropped = total - entries.len();
    if dropped > 0 {
        tracing::warn!(dropped, "exclusions.json: invalid entries dropped");
    }
    entries
}

impl Engine {
    /// FR-061 list in the order added, with icons.
    pub async fn exclusions_list(&self) -> Result<Vec<ExcludedApp>, AppError> {
        let rows = self.exclusions.snapshot().iter().map(Entry::row).collect();
        Ok(self.exclusions.icons.fill(&self.platform.apps, rows).await)
    }

    /// Validates (before any file access), de-dups by key, stores; the whole list back.
    pub async fn exclusion_add(&self, req: ExclusionPathReq) -> Result<Vec<ExcludedApp>, AppError> {
        let ex = &self.exclusions;
        let writer = ex.writer.lock().await;
        let key = ex.own.check(&req.path).map_err(reject_error)?;
        let mut next = ex.snapshot();
        admit(&keys_of(&next), &key).map_err(reject_error)?;
        let entry = Entry::new(key, req.path);
        let name = entry.name.clone();
        next.push(entry);
        ex.commit(&self.store, next).await?;
        tracing::info!(%name, "exclusion added");
        drop(writer);
        self.exclusions_list().await
    }

    /// Removes the entry with the same key; an unknown or unkeyable path leaves the list unchanged.
    pub async fn exclusion_remove(
        &self,
        req: ExclusionPathReq,
    ) -> Result<Vec<ExcludedApp>, AppError> {
        let ex = &self.exclusions;
        let writer = ex.writer.lock().await;
        let mut next = ex.snapshot();
        let before = next.len();
        if let Some(key) = key(&req.path) {
            next.retain(|e| e.key != key);
        }
        if next.len() != before {
            ex.commit(&self.store, next).await?;
            tracing::info!(name = %file_name(&req.path), "exclusion removed");
        }
        drop(writer);
        self.exclusions_list().await
    }

    /// "Add app": exes with a TCP/UDP endpoint now, addable ones only, minus ours and the listed ones,
    /// de-duplicated by key, sorted by name (case-insensitive), at most 500, with icons.
    pub async fn apps_with_connections(&self) -> Result<Vec<ExcludedApp>, AppError> {
        let apps = self.platform.apps.clone();
        let found = tokio::task::spawn_blocking(move || apps.apps_with_connections())
            .await
            .map_err(|_| EngineError::Internal("apps scan task failed"))?;
        let rows = candidates(
            &self.exclusions.own,
            &keys_of(&self.exclusions.snapshot()),
            found,
        );
        tracing::debug!(count = rows.len(), "apps with connections");
        Ok(self.exclusions.icons.fill(&self.platform.apps, rows).await)
    }

    /// Current D31 key set (for `setExclusions`, T056).
    pub fn exclusion_keys(&self) -> Vec<ExclusionKey> {
        self.exclusions.keys.borrow().clone()
    }

    /// Fires on every list change; the value is the whole key set.
    pub fn exclusion_watch(&self) -> watch::Receiver<Vec<ExclusionKey>> {
        self.exclusions.keys.subscribe()
    }
}

fn candidates(own: &OwnExes, listed: &[ExclusionKey], found: Vec<AppEntry>) -> Vec<Row> {
    let mut seen: HashSet<ExclusionKey> = listed.iter().cloned().collect();
    let mut rows = Vec::new();
    for app in found {
        let Ok(key) = own.check(&app.path) else {
            continue;
        };
        if seen.insert(key.clone()) {
            rows.push(Entry::new(key, app.path).into_row());
        }
    }
    rows.sort_by_cached_key(|r| r.name.to_lowercase());
    rows.truncate(MAX_CANDIDATES);
    rows
}
