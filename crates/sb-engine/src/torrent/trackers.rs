//! Tracker rule (D10): librqbit 9.1 sends HTTP(S) trackers through the SOCKS proxy (reqwest
//! `Proxy::all`), but UDP trackers, DHT and LSD go out directly. So `udp://` and any tracker naming
//! loopback/link-local are dropped before librqbit sees the torrent. librqbit 9.1 has no web seeds.

use std::net::{IpAddr, SocketAddr};

use librqbit::Magnet;
use sb_core::api::{AppError, ErrorCode};
use sb_core::socks::check_destination;
use url::{Host, Url};

const LOCALHOST: &str = "localhost";
const LOCALHOST_SUFFIX: &str = ".localhost";

/// HTTP(S) only (they pass the SOCKS destination rule after DNS); literal blocked IPs and
/// `localhost` names are dropped here as well, so nothing depends on proxy settings alone.
pub fn tracker_allowed(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(port) = url.port_or_known_default() else {
        return false;
    };
    match url.host() {
        Some(Host::Ipv4(ip)) => ip_allowed(IpAddr::V4(ip), port),
        Some(Host::Ipv6(ip)) => ip_allowed(IpAddr::V6(ip), port),
        Some(Host::Domain(name)) => !is_localhost_name(name),
        None => false,
    }
}

fn ip_allowed(ip: IpAddr, port: u16) -> bool {
    check_destination(SocketAddr::new(ip, port)).is_ok()
}

fn is_localhost_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name == LOCALHOST || name.ends_with(LOCALHOST_SUFFIX)
}

/// Allowed trackers, deduplicated, in their original order.
pub(super) fn filter_trackers<'a>(raw: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for tracker in raw.filter(|t| tracker_allowed(t)) {
        if !kept.iter().any(|k| k == tracker) {
            kept.push(tracker.to_owned());
        }
    }
    kept
}

/// The magnet with only allowed `tr=` entries (name and other extras dropped).
pub(super) fn filtered_magnet(uri: &str) -> Result<String, AppError> {
    let reject = || AppError::new(ErrorCode::InvalidTorrent);
    let magnet = Magnet::parse(uri).map_err(|_| reject())?;
    let info_hash = magnet.as_id20().ok_or_else(reject)?;
    let select_only = magnet.get_select_only();
    let trackers = filter_trackers(magnet.trackers.iter().map(String::as_str));
    Ok(Magnet::from_id20(info_hash, trackers, select_only).to_string())
}

/// A minimal `.torrent`: `announce` + `announce-list` from `trackers` and the original info
/// bytes (so the info-hash is unchanged). Keys are in bencode's required sorted order.
pub(super) fn rebuild_torrent(trackers: &[String], info_raw: &[u8]) -> Vec<u8> {
    let mut out = vec![b'd'];
    if let Some(first) = trackers.first() {
        put_str(&mut out, b"announce");
        put_str(&mut out, first.as_bytes());
        put_str(&mut out, b"announce-list");
        out.push(b'l');
        for tracker in trackers {
            out.push(b'l');
            put_str(&mut out, tracker.as_bytes());
            out.push(b'e');
        }
        out.push(b'e');
    }
    put_str(&mut out, b"info");
    out.extend_from_slice(info_raw);
    out.push(b'e');
    out
}

fn put_str(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}
