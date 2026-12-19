//! App log: `<data>/logs/app.log` (10 MB × 3, `RotatingWriter`), filter from `SB_LOG` (default info).

use std::path::Path;
use std::sync::Mutex;

use sb_core::logfile::{LOG_KEEP_FILES, LOG_MAX_BYTES, RotatingWriter};
use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::{EnvFilter, Targets};
use tracing_subscriber::prelude::*;

const LOG_DIR: &str = "logs";
const LOG_FILE: &str = "app.log";
const DEFAULT_FILTER: &str = "info";
/// librqbit logs tracker URLs (passkeys) and Debug-prints its SOCKS config with the password:
/// pinned at warn whatever `SB_LOG` says (qa/security-T009).
const TORRENT_TARGETS: [&str; 8] = [
    "librqbit",
    "librqbit_core",
    "librqbit_dht",
    "librqbit_peer_protocol",
    "librqbit_tracker_comms",
    "librqbit_upnp",
    "librqbit_buffers",
    "librqbit_bencode",
];
/// HTTP/TLS stacks that log URLs below info; capped at info even when `SB_LOG` asks for more.
const NET_TARGETS: [&str; 6] = [
    "reqwest",
    "hyper",
    "hyper_util",
    "rustls",
    "tokio_rustls",
    "h2",
];

/// Starts file logging; without a writable log dir the app runs without a log.
pub fn init(data_dir: &Path) {
    let dir = data_dir.join(LOG_DIR);
    let Ok(writer) = RotatingWriter::new(&dir, LOG_FILE, LOG_MAX_BYTES, LOG_KEEP_FILES) else {
        return;
    };
    let wanted = std::env::var("SB_LOG")
        .ok()
        .and_then(|raw| EnvFilter::try_new(raw).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT_FILTER));
    let cap = Targets::new()
        .with_default(LevelFilter::TRACE)
        .with_targets(NET_TARGETS.map(|t| (t, LevelFilter::INFO)))
        .with_targets(TORRENT_TARGETS.map(|t| (t, LevelFilter::WARN)));
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(Mutex::new(writer))
        .with_ansi(false)
        .with_filter(wanted)
        .with_filter(cap);
    let _ = tracing_subscriber::registry().with(layer).try_init();
}
