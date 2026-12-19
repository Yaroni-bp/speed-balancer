//! L09 categories (ARCHITECTURE §16.6): `suggest` makes the category folder ready for `link_probe` and
//! `torrent_inspect` (one level under `downloadDir`, write check, fallback). Stateless.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use sb_core::api::{CategoryId, Settings};
use sb_core::category::{category_dir, id_str, item};

use crate::engine::Engine;
use crate::ids::uuid_v4;
use crate::queue::check_save_dir_sync;

/// Where the add dialog starts; `fallback` = the category folder was not usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub dir: String,
    pub fallback: bool,
}

/// Blocking. Sorting off → `downloadDir` as is, no disk access; on → the category folder made
/// ready, any failure → `downloadDir` + `fallback` with one warn line (category id + error kind).
pub fn suggest(settings: &Settings, id: CategoryId) -> Suggestion {
    let download_dir = settings.download_dir.clone();
    if !settings.categories.sort_by_type {
        return Suggestion {
            dir: download_dir,
            fallback: false,
        };
    }
    match ready_dir(settings, id) {
        Ok(dir) => Suggestion {
            dir,
            fallback: false,
        },
        Err(kind) => {
            tracing::warn!(category = id_str(id), error = ?kind, "category folder unusable, download folder used");
            Suggestion {
                dir: download_dir,
                fallback: true,
            }
        }
    }
}

/// A set override is re-validated and never created; the default folder is created one level
/// under an existing, valid `downloadDir`. Both must pass the write check.
fn ready_dir(settings: &Settings, id: CategoryId) -> Result<String, io::ErrorKind> {
    let invalid = |_| io::ErrorKind::InvalidInput;
    if let Some(folder) = item(&settings.categories.items, id).folder.as_deref() {
        let dir = check_save_dir_sync(folder).map_err(invalid)?;
        require_dir(&dir)?;
        write_check(&dir)?;
        return Ok(folder.to_owned());
    }
    let base = check_save_dir_sync(&settings.download_dir).map_err(invalid)?;
    require_dir(&base)?;
    let target = category_dir(&settings.download_dir, id, None);
    let dir = PathBuf::from(&target);
    match fs::create_dir(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.kind()),
        _ => require_dir(&dir)?,
    }
    write_check(&dir)?;
    Ok(target)
}

fn require_dir(dir: &Path) -> Result<(), io::ErrorKind> {
    let meta = fs::metadata(dir).map_err(|e| e.kind())?;
    if meta.is_dir() {
        Ok(())
    } else {
        Err(io::ErrorKind::NotADirectory)
    }
}

/// Creates and deletes `.sb-write-<uuid>.tmp`; either step failing means not writable.
fn write_check(dir: &Path) -> Result<(), io::ErrorKind> {
    let id = uuid_v4().map_err(|_| io::ErrorKind::Other)?;
    let probe = dir.join(format!(".sb-write-{id}.tmp"));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| e.kind())?;
    fs::remove_file(&probe).map_err(|e| e.kind())
}

impl Engine {
    /// `suggest` with the current settings, off the async runtime; a lost task counts as fallback.
    pub(crate) async fn category_suggestion(&self, id: CategoryId) -> Suggestion {
        let settings = self.settings();
        let fallback = Suggestion {
            dir: settings.download_dir.clone(),
            fallback: true,
        };
        tokio::task::spawn_blocking(move || suggest(&settings, id))
            .await
            .unwrap_or(fallback)
    }
}
