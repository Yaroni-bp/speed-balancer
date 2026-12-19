use serde::{Deserialize, Serialize};

/// One excluded app (FR-061). The path stays in the app; the helper only gets its D31 key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExcludedApp {
    /// Absolute local path as the user added it.
    pub path: String,
    /// File name of the exe; the only part that may appear in logs.
    pub name: String,
    /// 32 px icon as a `data:image/png;base64,` URL.
    pub icon: Option<String>,
}

/// `params.reason` of `invalid_input` (field `path`) from `exclusion_add`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExclusionRejectReason {
    /// Speed Balancer's own exe.
    #[serde(rename = "self")]
    OwnExe,
    NotExe,
    NotLocal,
    TooLong,
    Limit,
    Duplicate,
}

impl ExclusionRejectReason {
    /// The wire string, for `AppError::with_param("reason", …)`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OwnExe => "self",
            Self::NotExe => "not_exe",
            Self::NotLocal => "not_local",
            Self::TooLong => "too_long",
            Self::Limit => "limit",
            Self::Duplicate => "duplicate",
        }
    }
}
