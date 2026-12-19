//! Per-app exclusions (L06, ARCHITECTURE §16.4, D31): the key type, `normalize`/`key` (shared by app and
//! helper), the app-only `validate_path` and list rules, and the icon data URL.

mod icon;
#[cfg(test)]
mod tests;

use std::fmt::{self, Write as _};

use aws_lc_rs::digest;
use serde::Serialize;

use crate::api::{AppError, ExclusionRejectReason};
use crate::input::is_local_abs_path;
pub use crate::ipc::MAX_EXCLUSIONS;

pub use icon::icon_data_url;

/// Length of a key: lowercase hex SHA-256.
pub const KEY_LEN: usize = 64;
/// Longest Win32 path, in UTF-16 units.
pub const MAX_PATH_UNITS: usize = 32_767;
/// Domain separator hashed before the normalized path (D31).
const KEY_DOMAIN: &[u8] = b"sb-exclusion-v1\0";
const LONG_PREFIX: &str = r"\\?\";
const EXE_EXT: &str = ".exe";

/// A D31 key. Built only by `key` and `ipc::validate_exclusion_keys`, so no code compares raw
/// wire strings; `Debug` never prints it (helper logs carry the count only).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct ExclusionKey(String);

impl ExclusionKey {
    /// Exactly `KEY_LEN` bytes of `0-9`/`a-f`, checked on bytes (`is_ascii_hexdigit` alone would
    /// accept uppercase).
    pub(crate) fn from_wire(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let ok =
            bytes.len() == KEY_LEN && bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        ok.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExclusionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExclusionKey(***)")
    }
}

/// D31 normal form `X:\A\B.EXE` (ARCHITECTURE §16.4 steps 1–7); `None` for anything that is not a
/// drive-absolute path. Never touches the filesystem.
pub fn normalize(path: &str) -> Option<String> {
    if path.encode_utf16().count() > MAX_PATH_UNITS {
        return None;
    }
    let path = strip_long_prefix(path)?.replace('/', "\\");
    let bytes = path.as_bytes();
    let drive_root =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !drive_root {
        return None;
    }
    let mut out = String::with_capacity(path.len());
    out.push(char::from(bytes[0].to_ascii_uppercase()));
    out.push(':');
    for part in path[3..].split('\\').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." {
            return None;
        }
        out.push('\\');
        out.extend(part.chars().map(fold_char));
    }
    if out.len() == 2 {
        out.push('\\');
    }
    Some(out)
}

/// `\\?\X:\…` → `X:\…`; any other long, device or UNC prefix → `None`.
fn strip_long_prefix(path: &str) -> Option<&str> {
    if let Some(rest) = path.strip_prefix(LONG_PREFIX) {
        let b = rest.as_bytes();
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
        return drive.then_some(rest);
    }
    let device = [r"\\.\", r"\??\", r"\\", "//"]
        .iter()
        .any(|p| path.starts_with(p));
    (!device).then_some(path)
}

/// NTFS-like simple upcase: a char whose upper case is not exactly one char stays as it is (`ß`).
fn fold_char(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// The one D31 function: lowercase hex SHA-256 of the domain + UTF-8 of `normalize(path)`.
pub fn key(path: &str) -> Option<ExclusionKey> {
    let normal = normalize(path)?;
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(KEY_DOMAIN);
    ctx.update(normal.as_bytes());
    let hex = ctx
        .finish()
        .as_ref()
        .iter()
        .fold(String::with_capacity(KEY_LEN), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
    Some(ExclusionKey(hex))
}

/// App-side check of a user-supplied exe path, before any filesystem, shell or icon call:
/// too_long → not_local → not_exe → self (same key as the running exe).
pub fn validate_path(path: &str, self_exe: &str) -> Result<(), ExclusionRejectReason> {
    if path.encode_utf16().count() > MAX_PATH_UNITS {
        return Err(ExclusionRejectReason::TooLong);
    }
    // `is_local_abs_path` adds the UNC/device/`//`/`\??\`, ADS colon, NUL/control and DOS-name rules.
    if !is_local_abs_path(path) || has_stripped_tail(path) || normalize(path).is_none() {
        return Err(ExclusionRejectReason::NotLocal);
    }
    if !has_exe_ext(file_name(path)) {
        return Err(ExclusionRejectReason::NotExe);
    }
    if key(self_exe).is_some_and(|own| key(path) == Some(own)) {
        return Err(ExclusionRejectReason::OwnExe);
    }
    Ok(())
}

/// A component ending in `.` or a space: Win32 strips those, so the path aliases another one with a
/// different key (SEC-T055 L1). D31 itself stays literal; only the app refuses such input.
fn has_stripped_tail(path: &str) -> bool {
    path.split(['\\', '/'])
        .any(|part| part.ends_with('.') || part.ends_with(' '))
}

fn has_exe_ext(name: &str) -> bool {
    let start = name.len().saturating_sub(EXE_EXT.len());
    name.get(start..)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(EXE_EXT))
}

/// List rules for a new entry: `duplicate` (same key listed) before `limit` (`MAX_EXCLUSIONS` reached).
pub fn admit(listed: &[ExclusionKey], new: &ExclusionKey) -> Result<(), ExclusionRejectReason> {
    if listed.contains(new) {
        return Err(ExclusionRejectReason::Duplicate);
    }
    if listed.len() >= MAX_EXCLUSIONS {
        return Err(ExclusionRejectReason::Limit);
    }
    Ok(())
}

/// `invalid_input` {field `path`, reason}; never carries path text.
pub fn reject_error(reason: ExclusionRejectReason) -> AppError {
    AppError::invalid_input("path").with_param("reason", reason.as_str())
}

/// Last component after `\` or `/`: the only part of an exe path that may be logged or shown as `name`.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}
