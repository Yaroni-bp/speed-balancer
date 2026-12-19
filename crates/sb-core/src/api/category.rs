use serde::{Deserialize, Serialize};

/// Built-in, fixed set (ARCHITECTURE §16.6); folder names and default lists live in `crate::category`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CategoryId {
    Video,
    Audio,
    Images,
    Documents,
    Archives,
    Programs,
    Other,
}

impl CategoryId {
    /// The wire string (error params, log fields); a test pins it to the serde form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Images => "images",
            Self::Documents => "documents",
            Self::Archives => "archives",
            Self::Programs => "programs",
            Self::Other => "other",
        }
    }
}

/// Checks live in `crate::category` (T070).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CategorySettings {
    pub extensions: Vec<String>,
    /// Absolute local folder; `None` = `<downloadDir>\<Folder name>`.
    pub folder: Option<String>,
}

/// One named field per id, so all 7 are always present on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CategoryItems {
    pub video: CategorySettings,
    pub audio: CategorySettings,
    pub images: CategorySettings,
    pub documents: CategorySettings,
    pub archives: CategorySettings,
    pub programs: CategorySettings,
    pub other: CategorySettings,
}

/// "Sort downloads by type"; defaults live in `crate::settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Categories {
    pub sort_by_type: bool,
    pub items: CategoryItems,
}

/// `params.reason` of `invalid_input` (field `categories`) from `settings_update`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryRejectReason {
    InvalidExtension,
    Duplicate,
    TooMany,
    InvalidFolder,
}

impl CategoryRejectReason {
    /// The wire string, for `AppError::with_param("reason", …)`; a test pins it to the serde form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidExtension => "invalid_extension",
            Self::Duplicate => "duplicate",
            Self::TooMany => "too_many",
            Self::InvalidFolder => "invalid_folder",
        }
    }
}
