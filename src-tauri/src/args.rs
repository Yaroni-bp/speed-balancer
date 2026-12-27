//! Command arguments: parsed here instead of by Tauri, so a bad `req` rejects with `AppError`
//! (`invalid_input` + `params.field`) rather than a raw serde string (ARCHITECTURE §9).

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use sb_core::api::{AppError, ErrorCode};
use serde::de::DeserializeOwned;
use serde_json::Value;

const REQ: &str = "req";
const WRITE_PROBE_BYTES: usize = 8;

/// Every field name of the contract's request types; a serde error names one of these or `req`,
/// so text from the webview is never echoed back.
const FIELDS: [&str; 49] = [
    "id",
    "selected",
    "mode",
    "confirmVpn",
    "balancing",
    "url",
    "inspectId",
    "source",
    "kind",
    "uri",
    "path",
    "token",
    "mirrors",
    "fileIndexes",
    "saveDir",
    "channelIds",
    "deleteFiles",
    "target",
    "language",
    "theme",
    "downloadDir",
    "maxActiveDownloads",
    "connectionsPerChannel",
    "spreadOverServers",
    "autoTuneConnections",
    "useMirrors",
    "torrentIncoming",
    "keepSeeding",
    "schedule",
    "enabled",
    "days",
    "startMin",
    "stopMin",
    "handoffId",
    "ids",
    "action",
    "browser",
    "speedLimit",
    "bytesPerSec",
    "role",
    "cap",
    "capBytes",
    "resetDay",
    "range",
    "categories",
    "sortByType",
    "items",
    "extensions",
    "folder",
];

/// Deserializes `req` with the DTO's `deny_unknown_fields` rules.
pub fn parse<T: DeserializeOwned>(req: Option<Value>) -> Result<T, AppError> {
    let value = req.ok_or_else(|| AppError::invalid_input(REQ))?;
    serde_json::from_value(value).map_err(|e| AppError::invalid_input(field_of(&e.to_string())))
}

/// The first backtick-quoted name in a serde message (`missing field `id``), if it is a contract field.
fn field_of(message: &str) -> &'static str {
    let quoted = message.split('`').nth(1).unwrap_or_default();
    FIELDS
        .iter()
        .find(|f| **f == quoted)
        .copied()
        .unwrap_or(REQ)
}

/// `saveDir`: absolute local path (no UNC/device), an existing folder, and writable (probe file).
pub async fn check_save_dir(raw: &str) -> Result<(), AppError> {
    let dir = sb_core::input::check_save_dir(raw)?;
    let probe_name = format!(
        ".sb-write-{}.tmp",
        sb_engine::ids::random_hex(WRITE_PROBE_BYTES)?
    );
    let checked = tokio::task::spawn_blocking(move || probe_writable(&dir, &probe_name))
        .await
        .map_err(|_| AppError::new(ErrorCode::Internal))?;
    match checked {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            Err(AppError::new(ErrorCode::NoWritePermission))
        }
        Err(_) => Err(AppError::invalid_input("saveDir")),
    }
}

fn probe_writable(dir: &Path, name: &str) -> io::Result<()> {
    if !std::fs::metadata(dir)?.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    let probe: PathBuf = dir.join(name);
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(&probe)
}
