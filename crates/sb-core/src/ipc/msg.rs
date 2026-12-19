//! Wire types of contracts/helper-pipe.md (serde mirror, unknown fields rejected).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::api::Balancing;

/// The only protocol version this build speaks.
pub const PROTOCOL: u32 = 2;
/// Longest `error.detail`, in characters.
pub const MAX_ERROR_DETAIL: usize = 200;

/// Launch token from argv; `Debug` never prints it and `==` is constant-time.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Token(pub String);

impl Token {
    /// Constant-time comparison (the length is not secret: the token is always 64 hex chars).
    pub fn ct_eq(&self, expected: &str) -> bool {
        let (a, b) = (self.0.as_bytes(), expected.as_bytes());
        if a.len() != b.len() {
            return false;
        }
        // black_box keeps the optimizer from turning the fold into an early-exit compare.
        let diff = a
            .iter()
            .zip(b)
            .fold(0u8, |acc, (x, y)| std::hint::black_box(acc | (x ^ y)));
        diff == 0
    }
}

/// Only exists so message enums can derive `PartialEq`; it never short-circuits.
impl PartialEq for Token {
    fn eq(&self, other: &Self) -> bool {
        self.ct_eq(&other.0)
    }
}

impl Eq for Token {}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(***)")
    }
}

/// One channel as the app hands it to the helper (protocol 2: every field always serialized).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelSpec {
    pub luid: u64,
    pub if_index: u32,
    pub weight: u32,
    pub healthy: bool,
    pub is_default: bool,
    /// Download rate of the channel's flows together (`settings::LIMIT_BPS`); missing decodes as `None`.
    pub limit_bps: Option<u64>,
    /// Cap reached: close the channel's open flows (requires `healthy: false`).
    pub close_flows: bool,
}

/// Relayed payload bytes of one channel, cumulative since `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelBytes {
    pub luid: u64,
    /// Remote -> TUN.
    pub rx: u64,
    /// TUN -> remote.
    pub tx: u64,
}

/// App -> helper. `id` is echoed as `re` in the reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AppMsg {
    Hello {
        id: u32,
        protocol: u32,
        token: Token,
    },
    Start {
        id: u32,
        balancing: Balancing,
        channels: Vec<ChannelSpec>,
    },
    Update {
        id: u32,
        channels: Vec<ChannelSpec>,
    },
    SetBalancing {
        id: u32,
        balancing: Balancing,
    },
    /// The whole exclusion set; raw text until `validate_exclusion_keys` turns it into keys.
    SetExclusions {
        id: u32,
        keys: Vec<String>,
    },
    Ping {
        id: u32,
    },
    Stop {
        id: u32,
    },
}

/// Session state reported in `pong`; also the flow assigner's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HelperState {
    Active,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperErrorCode {
    InvalidChannels,
    InvalidExclusions,
    DriverFailed,
    ApplyFailed,
    RestoreFailed,
    BadState,
}

/// Helper -> app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HelperMsg {
    HelloOk {
        re: u32,
        protocol: u32,
        helper_version: String,
        recovered: bool,
    },
    Ok {
        re: u32,
    },
    Pong {
        re: u32,
        state: HelperState,
        flows: u32,
        /// One entry per LUID of the current set, at most `MAX_CHANNELS`, unique.
        channel_bytes: Vec<ChannelBytes>,
    },
    Stopped {
        re: u32,
        restored: bool,
    },
    Error {
        re: Option<u32>,
        code: HelperErrorCode,
        detail: String,
    },
}

impl HelperMsg {
    /// Builds an `error` reply with `detail` cut to the contract's 200 characters.
    pub fn error(re: Option<u32>, code: HelperErrorCode, detail: &str) -> Self {
        let detail = detail.chars().take(MAX_ERROR_DETAIL).collect();
        Self::Error { re, code, detail }
    }
}
