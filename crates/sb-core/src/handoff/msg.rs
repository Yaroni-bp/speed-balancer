//! Wire types of contracts/native-messaging.ts (extension <-> host) and contracts/handoff-pipe.md
//! (host <-> app). Every message is untrusted; `validate` (T033) checks the field limits.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::api::HandoffId;

/// The only native-messaging protocol version this build speaks (`NM_PROTOCOL`).
pub const NM_PROTOCOL: u32 = 1;

/// The `v` field: (de)serializes only as `1`, so another version fails the schema check.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct V1;

impl TryFrom<u32> for V1 {
    type Error = &'static str;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if value == NM_PROTOCOL {
            Ok(Self)
        } else {
            Err("unsupported protocol version")
        }
    }
}

impl From<V1> for u32 {
    fn from(_: V1) -> Self {
        NM_PROTOCOL
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandoffVia {
    Download,
    ContextMenu,
}

/// `ExtToHost.handoff` as the extension sends it (with `v`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtHandoff {
    pub v: V1,
    pub id: HandoffId,
    pub url: String,
    pub file_name: Option<String>,
    pub size_bytes: Option<u64>,
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
    /// `Cookie` header value; lives in the app's memory only (FR-051).
    pub cookies: Option<String>,
    pub via: HandoffVia,
}

/// `HostMsg.handoff`: the same fields without `v` (host -> app pipe).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PipeHandoff {
    pub id: HandoffId,
    pub url: String,
    pub file_name: Option<String>,
    pub size_bytes: Option<u64>,
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
    pub cookies: Option<String>,
    pub via: HandoffVia,
}

/// URL, referrer, user agent and cookies are secrets in logs (FR-051): only id and via are shown.
fn fmt_handoff(f: &mut fmt::Formatter<'_>, name: &str, id: &str, via: HandoffVia) -> fmt::Result {
    f.debug_struct(name)
        .field("id", &id)
        .field("via", &via)
        .finish_non_exhaustive()
}

impl fmt::Debug for ExtHandoff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_handoff(f, "ExtHandoff", &self.id, self.via)
    }
}

impl fmt::Debug for PipeHandoff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_handoff(f, "PipeHandoff", &self.id, self.via)
    }
}

/// Extension -> host, one message per `sendNativeMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ExtToHost {
    Ping { v: V1 },
    Handoff(ExtHandoff),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppPresence {
    Running,
    NotRunning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefuseReason {
    Invalid,
    RateLimited,
    QueueFull,
    AppUnavailable,
}

/// Host -> extension, exactly one reply per request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HostToExt {
    Pong {
        v: V1,
        app: AppPresence,
    },
    Accepted {
        v: V1,
        id: HandoffId,
    },
    Refused {
        v: V1,
        id: Option<HandoffId>,
        reason: RefuseReason,
    },
}

/// Host -> app over the handoff pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HostMsg {
    Ping {},
    Handoff(PipeHandoff),
}

/// The app's subset of refuse reasons (`appUnavailable` is the host's own verdict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppRefuseReason {
    Invalid,
    RateLimited,
    QueueFull,
}

/// App -> host reply on the handoff pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AppReply {
    Pong {},
    Accepted {
        id: HandoffId,
    },
    Refused {
        id: Option<HandoffId>,
        reason: AppRefuseReason,
    },
}
