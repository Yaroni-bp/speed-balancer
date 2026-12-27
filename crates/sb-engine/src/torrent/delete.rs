//! `deleteFiles` for a torrent item, fail closed: only relative paths that pass `names`, only
//! regular files (never links) whose real folder lies under the item's `saveDir`.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use librqbit::api::TorrentIdOrHash;
use librqbit::{ManagedTorrent, Session};
use sb_core::api::{AppError, DownloadRemoved, DownloadState, ErrorCode};
use sb_core::names::{check_relative_path, sanitize};

use super::Item;
use super::control::internal;
use super::session::{handle_for, info_hash_id};
use crate::engine::Engine;
use crate::platform::EngineEvent;
use crate::store::DownloadRecord;

/// Every non-padding file librqbit created for this torrent (it creates unselected files too);
/// a relative path that `names` rejects is left out.
fn own_files(handle: &ManagedTorrent, record: &DownloadRecord) -> Vec<PathBuf> {
    let Some(metadata) = handle.metadata.load_full() else {
        return Vec::new();
    };
    let output = PathBuf::from(&record.part_path);
    metadata
        .file_infos
        .iter()
        .filter(|f| !f.attrs.padding)
        .filter_map(|f| checked_relative(&f.relative_filename))
        .map(|rel| output.join(rel))
        .collect()
}

/// The same list from inspect's `a/b/c` paths (an item already released from librqbit).
pub(super) fn listed_files<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    output: &Path,
) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter_map(|p| check_relative_path(p).ok())
        .map(|rel| output.join(rel))
        .collect()
}

/// The path again through `names` (same rule as inspect); `None` for any non-plain component.
fn checked_relative(rel: &Path) -> Option<PathBuf> {
    let parts = rel
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<&str>>>()?;
    check_relative_path(&parts.join("/")).ok()
}

/// The output folder is `saveDir` itself or one sanitized folder directly in it (see `layout`).
fn output_allowed(output: &Path, save_dir: &Path) -> bool {
    if output == save_dir {
        return true;
    }
    let name = output.file_name().and_then(|n| n.to_str());
    output.parent() == Some(save_dir) && name.is_some_and(|n| sanitize(n) == n)
}

/// Deletes the files, then empty folders below the output folder (never `saveDir` itself).
async fn delete_files(files: Vec<PathBuf>, record: &DownloadRecord) {
    let save_dir = PathBuf::from(&record.save_dir);
    let output = PathBuf::from(&record.part_path);
    if !output_allowed(&output, &save_dir) {
        tracing::warn!(download_id = %record.id, "torrent folder outside saveDir, files kept");
        return;
    }
    let id = record.id.clone();
    let work = move || {
        let Ok(root) = fs::canonicalize(&save_dir) else {
            tracing::warn!(download_id = %id, "saveDir unreadable, torrent files kept");
            return;
        };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for file in &files {
            if let Err(e) = remove_contained(file, &root)
                && e.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(download_id = %id, kind = ?e.kind(), "torrent file not deleted");
            }
            dirs.extend(
                file.ancestors()
                    .skip(1)
                    .take_while(|d| *d != save_dir)
                    .map(Path::to_path_buf),
            );
        }
        remove_empty_dirs(dirs, &root);
    };
    let _ = tokio::task::spawn_blocking(work).await;
}

/// The real (link-resolved) folder of `path` lies under `root` (already canonical).
fn real_parent_inside(path: &Path, root: &Path) -> io::Result<bool> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(fs::canonicalize(parent)?.starts_with(root))
}

/// Removes a regular file whose real folder is under `root`; anything else is kept.
fn remove_contained(file: &Path, root: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(file)?;
    if meta.is_file() && real_parent_inside(file, root)? {
        fs::remove_file(file)?;
    }
    Ok(())
}

/// Deepest first, so a parent is tried after its children; links and junctions are skipped.
fn remove_empty_dirs(mut dirs: Vec<PathBuf>, root: &Path) {
    dirs.sort_by(|a, b| {
        b.components()
            .count()
            .cmp(&a.components().count())
            .then_with(|| a.cmp(b))
    });
    dirs.dedup();
    for dir in dirs {
        let plain = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
        if plain && real_parent_inside(&dir, root).unwrap_or(false) {
            // Fails while not empty, which is exactly when it must stay.
            let _ = fs::remove_dir(dir);
        }
    }
}

/// Which files a remove may delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletePolicy {
    None,
    /// `download_remove` with `deleteFiles` (contract: completed data too).
    All,
    /// Bulk remove: partial data only, never data of an item that ever finished (A20).
    UnfinishedOnly,
}

impl DeletePolicy {
    /// `download_remove`'s `deleteFiles`.
    pub fn requested(delete_files: bool) -> Self {
        if delete_files { Self::All } else { Self::None }
    }

    /// Decided on the record as it left the list, never on an earlier copy.
    pub fn allows(self, record: &DownloadRecord) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::UnfinishedOnly => {
                sb_core::bulk::delete_files(record.state) && record.completed_at.is_none()
            }
        }
    }
}

impl Engine {
    /// Removes the item; deleting touches only its own files under its `saveDir`. The item leaves
    /// the list under the lock first, so a completion after this point cannot change it, and
    /// `policy` reads exactly that record. Then the store record goes (a failure deletes nothing);
    /// a seeding or checking item leaves the seeding session before any file is touched.
    pub async fn torrent_remove(
        self: &Arc<Self>,
        id: &str,
        policy: DeletePolicy,
    ) -> Result<(), AppError> {
        let _swap = self.torrent.swap.read().await;
        let session = self.torrent_session().await?;
        let item = self.take_for_remove(id).await?;
        let delete = policy.allows(&item.record);
        let hash = item
            .record
            .torrent
            .as_ref()
            .map(|t| t.info_hash.clone())
            .unwrap_or_default();
        if matches!(
            item.record.state,
            DownloadState::Seeding | DownloadState::Checking
        ) {
            self.seed_detach(&hash).await;
        }
        // A finished item is no longer in librqbit (see `release`): its files come from the copy.
        let files = match handle_for(&session, &hash) {
            Some(handle) => own_files(&handle, &item.record),
            None => self.released_files(&item.record).await,
        };
        if let Err(e) = release_from(&session, &hash).await {
            self.restore_removed(item).await;
            return Err(e);
        }
        if delete {
            delete_files(files, &item.record).await;
        }
        self.remove_torrent_copy(&hash).await;
        self.stats.clear_download(id);
        self.emit(EngineEvent::DownloadRemoved(DownloadRemoved {
            id: id.to_owned(),
        }));
        Ok(())
    }

    /// Out of the list under the lock, then out of the store; a failed store write puts it back.
    async fn take_for_remove(&self, id: &str) -> Result<Item, AppError> {
        let item = self
            .torrent
            .items()
            .remove(id)
            .ok_or(AppError::new(ErrorCode::NotFound))?;
        if let Err(e) = self.store.remove_download(id).await {
            self.torrent.items().insert(id.to_owned(), item);
            return Err(e.into());
        }
        Ok(item)
    }

    /// A removal that failed after the store record went: the item returns to the list and the
    /// store, so it survives a restart.
    async fn restore_removed(&self, item: Item) {
        if let Err(e) = self.store.save_download(&item.record).await {
            tracing::warn!(download_id = %item.record.id, error = %e, "saving torrent state failed");
        }
        self.torrent.items().insert(item.record.id.clone(), item);
    }
}

/// Deletes the torrent from the download session if it is there (its files stay).
async fn release_from(session: &Session, info_hash: &str) -> Result<(), AppError> {
    let Some(id20) = info_hash_id(info_hash) else {
        return Ok(());
    };
    if session.get(TorrentIdOrHash::Hash(id20)).is_none() {
        return Ok(());
    }
    session
        .delete(TorrentIdOrHash::Hash(id20), false)
        .await
        .map_err(|_| internal())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_folder_must_be_save_dir_or_one_plain_child() {
        let dir = Path::new("/home/u/Downloads");
        assert!(output_allowed(dir, dir));
        assert!(output_allowed(Path::new("/home/u/Downloads/Show"), dir));
        assert!(!output_allowed(Path::new("/home/u/Downloads2/Show"), dir));
        assert!(!output_allowed(Path::new("/home/u/Downloads/a/b"), dir));
        assert!(!output_allowed(Path::new("/home/u/Downloads/.."), dir));
        assert!(!output_allowed(Path::new("/home/u"), dir));
        assert!(output_allowed(Path::new("/home/u/Downloads/Set (1)"), dir));
        assert!(!output_allowed(Path::new("/home/u/Downloads/a:b"), dir));
    }

    #[test]
    fn listed_files_drop_unsafe_paths() {
        let output = Path::new("/home/u/Downloads/Set");
        let files = listed_files(["a/b.txt", "../x", "c:d", "con", "/etc/passwd"], output);
        assert_eq!(files, vec![Path::new("/home/u/Downloads/Set/a/b.txt")]);
    }

    #[test]
    fn relative_paths_are_rechecked_by_names() {
        let ok = checked_relative(Path::new("docs/readme.txt"));
        assert_eq!(ok, Some(PathBuf::from("docs").join("readme.txt")));
        for bad in ["../x", "/etc/passwd", "a/../../x", "con", "x:ads"] {
            assert!(checked_relative(Path::new(bad)).is_none(), "{bad}");
        }
    }
}
