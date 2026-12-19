use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Every failure that crosses UI <-> core (`ErrorCode` in tauri-ipc.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidInput,
    InvalidUrl,
    InvalidTorrent,
    NotFound,
    InvalidState,
    AlreadyExists,
    ProbeTimeout,
    DnsFailed,
    ConnectFailed,
    TlsFailed,
    HttpStatus,
    TooManyRedirects,
    NoChannels,
    MetadataCancelled,
    BrowserAuthRequired,
    DiskFull,
    NoWritePermission,
    FileMissing,
    FilesChanged,
    ElevationDeclined,
    VpnConfirmRequired,
    HelperFailed,
    HelperLost,
    DriverFailed,
    SessionBusy,
    AutostartFailed,
    Internal,
}

/// A message-template value; never a secret or a full URL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Int(i64),
    Float(f64),
    Str(String),
}

impl From<&str> for ParamValue {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<i64> for ParamValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[error("{code:?}")]
pub struct AppError {
    pub code: ErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, ParamValue>>,
}

impl AppError {
    pub fn new(code: ErrorCode) -> Self {
        Self { code, params: None }
    }

    pub fn with_param(mut self, key: &str, value: impl Into<ParamValue>) -> Self {
        self.params
            .get_or_insert_with(BTreeMap::new)
            .insert(key.to_owned(), value.into());
        self
    }

    /// `invalid_input` naming the request field that failed (`params.field`).
    pub fn invalid_input(field: &str) -> Self {
        Self::new(ErrorCode::InvalidInput).with_param("field", field)
    }
}

impl From<ErrorCode> for AppError {
    fn from(code: ErrorCode) -> Self {
        Self::new(code)
    }
}
