//! Resume validator decision (ETag, Last-Modified, size) and the saved-progress check.

#[cfg(test)]
mod tests;

use crate::ranges::RangeSet;

/// What identifies the remote file version: saved at the start, compared on every resume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeDecision {
    /// Same file: keep the saved ranges.
    Continue,
    /// The file changed (or can't be confirmed unchanged): drop progress, start from zero.
    Restart,
}

/// Restart when any saved validator is now missing or different; continue when all match.
pub fn decide(saved: &Validators, now: &Validators) -> ResumeDecision {
    let etag_ok = same(saved.etag.as_deref(), now.etag.as_deref(), etag_key);
    let date_ok = same(
        saved.last_modified.as_deref(),
        now.last_modified.as_deref(),
        str::trim,
    );
    let size_ok = saved.size.is_none_or(|s| now.size == Some(s));
    if etag_ok && date_ok && size_ok {
        ResumeDecision::Continue
    } else {
        ResumeDecision::Restart
    }
}

/// A saved field matches when it was not saved, or the current value is equal after `key`.
fn same(saved: Option<&str>, now: Option<&str>, key: fn(&str) -> &str) -> bool {
    match (saved, now) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(a), Some(b)) => key(a) == key(b),
    }
}

/// Whether an answer shows another file: a validator both sides have differs. A missing one proves
/// nothing here, unlike in `decide`: a 206 may leave them out.
pub fn contradicts(saved: &Validators, now: &Validators) -> bool {
    let differs = |saved: &Option<String>, now: &Option<String>, key: fn(&str) -> &str| {
        now.is_some() && !same(saved.as_deref(), now.as_deref(), key)
    };
    differs(&saved.etag, &now.etag, etag_key)
        || differs(&saved.last_modified, &now.last_modified, str::trim)
}

/// Some servers flip between weak and strong forms of the same tag.
fn etag_key(etag: &str) -> &str {
    let etag = etag.trim();
    etag.strip_prefix("W/").unwrap_or(etag)
}

/// Rebuilds saved `doneRanges` (`[start, end)` pairs) for a file of `size` bytes. The item file is
/// read back from disk, so any pair that is empty, reversed or past `size` rejects it all (None →
/// restart rather than trust bytes that can't be accounted for).
pub fn restore_done(saved: &[[u64; 2]], size: u64) -> Option<RangeSet> {
    let mut done = RangeSet::new();
    for &[start, end] in saved {
        if start >= end || end > size {
            return None;
        }
        done.insert(start..end);
    }
    Some(done)
}

/// Done ranges as the `[start, end)` pairs `doneRanges` stores.
pub fn save_done(done: &RangeSet) -> Vec<[u64; 2]> {
    done.ranges().iter().map(|r| [r.start, r.end]).collect()
}
