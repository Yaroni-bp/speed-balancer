//! Turning safe names into paths: the one join helper, torrent relative paths, collisions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{MAX_NAME_UTF16, sanitize, split_ext, take_utf16, utf16_len};
use crate::api::{AppError, ErrorCode};

/// Stem room kept when a numbered name has a huge extension (two units fit any one char).
const MIN_STEM_UTF16: usize = 2;

/// The only way engines build a file path from an untrusted name: the result's parent is `dir`.
pub fn join_name(dir: &Path, raw_name: &str) -> PathBuf {
    dir.join(sanitize(raw_name))
}

/// Validates a torrent file path (`a/b/c.iso`) component by component. Rejects absolute,
/// drive, `.`/`..`, empty, reserved, ADS (`x:y`) and any component `sanitize` would change.
pub fn check_relative_path(rel: &str) -> Result<PathBuf, AppError> {
    let reject = || AppError::new(ErrorCode::InvalidTorrent);
    if rel.is_empty() || rel.starts_with(['/', '\\']) {
        return Err(reject());
    }
    let mut out = PathBuf::new();
    for part in rel.split(['/', '\\']) {
        if part.is_empty() || sanitize(part) != part {
            return Err(reject());
        }
        out.push(part);
    }
    Ok(out)
}

/// `name` if free in `existing`, else `name (1).ext`, `name (2).ext`, …; compared
/// case-insensitively like NTFS. `name` must already be sanitized.
pub fn unique_name<I, S>(existing: I, name: &str) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let taken: HashSet<String> = existing.into_iter().map(|s| fold(s.as_ref())).collect();
    if !taken.contains(&fold(name)) {
        return name.to_owned();
    }
    let (stem, ext) = split_ext(name);
    (1u32..)
        .map(|n| numbered(stem, ext, n))
        .find(|candidate| !taken.contains(&fold(candidate)))
        .unwrap_or_default()
}

/// `stem (n).ext` within `MAX_NAME_UTF16`; an over-long extension is shortened so the stem keeps
/// room and the result stays unchanged by `sanitize` (no leading space, no trailing dot).
fn numbered(stem: &str, ext: &str, n: u32) -> String {
    let suffix = format!(" ({n})");
    let room = MAX_NAME_UTF16.saturating_sub(utf16_len(&suffix));
    let ext = take_utf16(ext, room.saturating_sub(MIN_STEM_UTF16)).trim_end_matches(['.', ' ']);
    let budget = room.saturating_sub(utf16_len(ext));
    format!("{}{suffix}{ext}", take_utf16(stem, budget))
}

fn fold(name: &str) -> String {
    name.to_lowercase()
}
