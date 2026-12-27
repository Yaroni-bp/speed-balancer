//! The extra links of an HTTP download (FR-077). A rejection carries `MirrorReject` params: the index
//! in the sent list, never the link.

use url::Url;

use super::{SourceUrl, parse_url};
use crate::api::AppError;

/// Most extra links per download.
pub const MAX_MIRRORS: usize = 5;

fn reject(reason: &str) -> AppError {
    AppError::invalid_input("mirrors").with_param("reason", reason)
}

fn reject_at(reason: &str, index: usize) -> AppError {
    reject(reason).with_param("index", i64::try_from(index).unwrap_or(i64::MAX))
}

/// Parsed mirrors of `main`: web links only, none equal to the main link or to another mirror.
pub fn check_mirrors(main: &Url, raw: &[String]) -> Result<Vec<Url>, AppError> {
    if raw.len() > MAX_MIRRORS {
        return Err(reject("too_many"));
    }
    let mut mirrors = Vec::with_capacity(raw.len());
    for (index, link) in raw.iter().enumerate() {
        let Ok(SourceUrl::Http(url)) = parse_url(link) else {
            return Err(reject_at("invalid_url", index));
        };
        if url == *main || mirrors.contains(&url) {
            return Err(reject_at("duplicate", index));
        }
        mirrors.push(url);
    }
    Ok(mirrors)
}
