//! The `.sbpart` file: reservation, positional writes, no-replace finish, contained deletion.
//! Every function here is blocking; callers run it through `spawn_blocking`.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use sb_core::names::{sanitize, unique_name};

use crate::platform::{FileId, NetPlatform};

pub(crate) const PART_EXT: &str = ".sbpart";
/// Names tried before giving up when other processes keep taking them.
const MAX_NAME_TRIES: usize = 1_000;

/// `<dir>/<name>.sbpart`.
pub(crate) fn part_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{PART_EXT}"))
}

/// `<dir>/<name>` for a sanitized stored name (anything else is re-sanitized, so it stays in `dir`).
pub(crate) fn final_path(dir: &Path, name: &str) -> PathBuf {
    sb_core::names::join_name(dir, name)
}

/// File names in `dir`.
pub(crate) fn dir_names(dir: &Path) -> io::Result<Vec<String>> {
    Ok(fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect())
}

/// Names that are taken in `dir`, counting the final names other parts will become.
fn reserved_names(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = dir_names(dir)?;
    let stems: Vec<String> = names
        .iter()
        .filter_map(|n| n.strip_suffix(PART_EXT).map(str::to_owned))
        .collect();
    names.extend(stems);
    Ok(names)
}

/// Picks a free name (no file `name`, no `name.sbpart`, not in `taken`) and creates its empty part
/// file without replacing anything. Returns the name and the part path.
pub(crate) fn reserve_part(
    dir: &Path,
    name: &str,
    taken: &[String],
) -> io::Result<(String, PathBuf)> {
    let mut existing = reserved_names(dir)?;
    existing.extend_from_slice(taken);
    for _ in 0..MAX_NAME_TRIES {
        let candidate = unique_name(&existing, name);
        let part = part_path(dir, &candidate);
        match File::create_new(&part) {
            Ok(_) => return Ok((candidate, part)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => existing.push(candidate),
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Truncates (or creates) the part file and preallocates `size` bytes as a sparse file.
pub(crate) fn create_part(
    path: &Path,
    size: Option<u64>,
    net: &dyn NetPlatform,
) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    net.mark_sparse(&file)?;
    if let Some(size) = size {
        file.set_len(size)?;
    }
    Ok(file)
}

/// Opens an existing part file to continue it; `NotFound` when it is gone.
pub(crate) fn open_part(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(path)
}

/// Writes all of `buf` at `offset` (positional, so streams never share a cursor).
#[cfg(unix)]
pub(crate) fn write_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

/// Writes all of `buf` at `offset`; `seek_write` may write less than asked, so it loops.
#[cfg(windows)]
pub(crate) fn write_at(file: &File, mut buf: &[u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_write(buf, offset) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                buf = &buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Moves the part to `dir/name` (or `name (n)`) and returns the name. `create_new` reserves the
/// target first and the part is renamed onto that own placeholder, so nothing is ever replaced.
pub(crate) fn finish(part: &Path, dir: &Path, name: &str) -> io::Result<String> {
    let name = sanitize(name);
    let mut existing = dir_names(dir)?;
    for _ in 0..MAX_NAME_TRIES {
        let candidate = unique_name(&existing, &name);
        let target = dir.join(&candidate);
        match File::create_new(&target) {
            Ok(placeholder) => {
                drop(placeholder);
                return match fs::rename(part, &target) {
                    Ok(()) => Ok(candidate),
                    Err(e) => {
                        let _ = fs::remove_file(&target);
                        Err(e)
                    }
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => existing.push(candidate),
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Deletes `path` only when it is a regular file (not a link) whose parent is `save_dir` and whose
/// name is a sanitized one; `Ok(false)` when it was skipped or already gone.
pub(crate) fn delete_inside(path: &Path, save_dir: &Path) -> io::Result<bool> {
    if !is_plain_child(path) {
        return Ok(false);
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let parent = path.parent().and_then(|p| fs::canonicalize(p).ok());
    let inside = parent.is_some() && parent == fs::canonicalize(save_dir).ok();
    if !meta.is_file() || !inside {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

/// Whether `path` is still the file the item wrote (same identity). No recorded identity, no file
/// or an unreadable one counts as not ours, so delete and open fail closed.
pub(crate) fn is_own_file(path: &Path, expected: Option<FileId>, net: &dyn NetPlatform) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    File::open(path)
        .and_then(|file| net.file_id(&file))
        .is_ok_and(|id| id == expected)
}

/// No `.`/`..` anywhere and a last component that `sanitize` leaves unchanged.
fn is_plain_child(path: &Path) -> bool {
    let no_dots = path
        .components()
        .all(|c| !matches!(c, Component::CurDir | Component::ParentDir));
    let name = path.file_name().and_then(|n| n.to_str());
    no_dots && name.is_some_and(|n| sanitize(n) == n)
}
