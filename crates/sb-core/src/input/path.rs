//! Windows path rules, implemented on strings so they behave the same in the Linux test container.

use std::fs;
use std::path::{Path, PathBuf};

use crate::api::{AppError, ErrorCode};
use crate::names::is_reserved;

/// Largest `.torrent` file we read.
pub const MAX_TORRENT_FILE_BYTES: u64 = 10 * 1024 * 1024;
const TORRENT_EXT: &str = ".torrent";

/// True only for a drive-absolute local path (`C:\dir`, `C:/dir`). Rejects UNC and device
/// paths (`\\host\…`, `\\?\…`, `\\.\…`), rooted (`\x`), drive-relative (`C:x`) and relative
/// paths, `.`/`..`, ADS colons, wildcard/control chars and DOS device components.
pub fn is_local_abs_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let drive_root = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    drive_root && raw[3..].split(['\\', '/']).all(is_plain_component)
}

fn is_plain_component(part: &str) -> bool {
    let bad_char = |c: char| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*');
    part != "." && part != ".." && !part.chars().any(bad_char) && !is_reserved(part)
}

/// Syntax check of a folder to save into; existence and write access are checked by the engine.
pub fn check_save_dir(raw: &str) -> Result<PathBuf, AppError> {
    if is_local_abs_path(raw) {
        Ok(PathBuf::from(raw))
    } else {
        Err(AppError::invalid_input("saveDir"))
    }
}

/// A local `.torrent` file: path syntax and extension first (no disk access for UNC/device
/// paths), then a regular file of at most 10 MiB. Every failure is `invalid_torrent`.
pub fn check_torrent_path(path: &Path) -> Result<(), AppError> {
    let reject = || AppError::new(ErrorCode::InvalidTorrent);
    let text = path.to_str().ok_or_else(reject)?;
    if !is_local_abs_path(text) || !has_torrent_ext(text) {
        return Err(reject());
    }
    check_torrent_file(path)
}

fn has_torrent_ext(text: &str) -> bool {
    let start = text.len().saturating_sub(TORRENT_EXT.len());
    text.get(start..)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(TORRENT_EXT))
}

/// Disk part of `check_torrent_path`, separate so it can be tested on any OS.
pub(super) fn check_torrent_file(path: &Path) -> Result<(), AppError> {
    let meta = fs::metadata(path).map_err(|_| AppError::new(ErrorCode::InvalidTorrent))?;
    if meta.is_file() && meta.len() <= MAX_TORRENT_FILE_BYTES {
        Ok(())
    } else {
        Err(AppError::new(ErrorCode::InvalidTorrent))
    }
}
