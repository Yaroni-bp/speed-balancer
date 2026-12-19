//! `exclusions.json` (ARCHITECTURE §16.4): path + name per app in the order added. Keys are never
//! persisted; the engine re-checks every entry on load. No `Debug`: entries hold full paths.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Loaded, STORE_VERSION, Store, StoreFile};
use crate::error::EngineError;

const EXCLUSIONS_FILE: &str = "exclusions.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoredApp {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExclusionsFile {
    pub version: u32,
    #[serde(deserialize_with = "lenient_apps")]
    pub apps: Vec<StoredApp>,
}

/// SEC-T055 L2: an entry of the wrong shape is dropped with one count-only warn line, so it never
/// quarantines the whole list (a non-array `apps` still does).
fn lenient_apps<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<StoredApp>, D::Error> {
    let values = Vec::<Value>::deserialize(d)?;
    let total = values.len();
    let apps: Vec<StoredApp> = values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect();
    let dropped = total - apps.len();
    if dropped > 0 {
        tracing::warn!(dropped, "exclusions.json: unreadable entries dropped");
    }
    Ok(apps)
}

impl ExclusionsFile {
    pub(crate) fn new(apps: Vec<StoredApp>) -> Self {
        Self {
            version: STORE_VERSION,
            apps,
        }
    }
}

impl StoreFile for ExclusionsFile {
    fn is_valid(&self) -> bool {
        self.version == STORE_VERSION
    }
}

impl Store {
    /// The stored list, unchecked; `Unreadable` freezes the file (never overwritten in this run).
    pub(crate) async fn load_exclusions(&self) -> Loaded<ExclusionsFile> {
        self.load_status(self.dir.join(EXCLUSIONS_FILE)).await
    }

    pub(crate) async fn save_exclusions(&self, file: &ExclusionsFile) -> Result<(), EngineError> {
        self.save(self.dir.join(EXCLUSIONS_FILE), file).await
    }
}
