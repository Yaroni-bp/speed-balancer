//! Validation of everything the UI, argv or a second instance hands to the core (ARCHITECTURE §8).

mod magnet;
mod mirrors;
mod path;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::Path;

use url::Url;

use crate::api::{AppError, ErrorCode, Incoming};
use crate::redact::Redacted;

pub use magnet::{MagnetLink, parse_magnet};
pub use mirrors::{MAX_MIRRORS, check_mirrors};
pub use path::{check_save_dir, check_torrent_path, is_local_abs_path};

/// Longest accepted link, in bytes.
pub const MAX_URL_BYTES: usize = 8 * 1024;
/// Most items taken from one command line; the rest are ignored.
pub const MAX_INCOMING: usize = 16;

/// A link the user may download: http(s) or magnet.
#[derive(Clone, PartialEq, Eq)]
pub enum SourceUrl {
    Http(Url),
    Magnet(MagnetLink),
}

impl fmt::Debug for SourceUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(url) => write!(f, "Http({})", Redacted(url)),
            Self::Magnet(link) => write!(f, "Magnet({link:?})"),
        }
    }
}

/// `http`/`https` with a host, or a `magnet:` with a BitTorrent info-hash.
pub fn parse_url(raw: &str) -> Result<SourceUrl, AppError> {
    let raw = raw.trim();
    if raw.len() > MAX_URL_BYTES {
        return Err(AppError::new(ErrorCode::InvalidUrl));
    }
    if magnet::has_magnet_scheme(raw) {
        return parse_magnet(raw).map(SourceUrl::Magnet);
    }
    let url = Url::parse(raw).map_err(|_| AppError::new(ErrorCode::InvalidUrl))?;
    let web = matches!(url.scheme(), "http" | "https") && url.host().is_some();
    if web {
        Ok(SourceUrl::Http(url))
    } else {
        Err(AppError::new(ErrorCode::InvalidUrl))
    }
}

/// Items from a command line (without the exe path): links, magnets and `.torrent` files.
/// Options and anything invalid are ignored; UNC/device paths are never touched on disk.
pub fn parse_incoming(args: &[String]) -> Vec<Incoming> {
    args.iter()
        .filter_map(|arg| incoming_from_arg(arg.trim()))
        .take(MAX_INCOMING)
        .collect()
}

fn incoming_from_arg(arg: &str) -> Option<Incoming> {
    if arg.starts_with('-') {
        return None;
    }
    match parse_url(arg) {
        Ok(SourceUrl::Http(url)) => return Some(Incoming::Url { value: url.into() }),
        Ok(SourceUrl::Magnet(link)) => return Some(Incoming::Magnet { value: link.uri }),
        Err(_) => {}
    }
    check_torrent_path(Path::new(arg)).ok()?;
    Some(Incoming::TorrentFile {
        path: arg.to_owned(),
    })
}
