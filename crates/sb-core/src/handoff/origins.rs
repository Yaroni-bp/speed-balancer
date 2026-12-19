//! The host's allow-list from contracts/extension-id.json (native-messaging.md §Host start).
//! Not authentication (SECURITY R20): it only keeps other extensions from talking to the host.

use std::sync::OnceLock;

use serde::Deserialize;

const EXTENSION_IDS: &str = include_str!("../../../../contracts/extension-id.json");
const CHROMIUM_SCHEME: &str = "chrome-extension:";
const CHROMIUM_ID_LEN: usize = 32;

/// The file also has `version` and `chromiumKey`, so unknown fields are allowed here.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionIds {
    chromium_id: Option<String>,
    gecko_id: Option<String>,
}

/// Exact values a browser may pass: `chrome-extension://<id>/` (Chrome form) and the gecko ID (Firefox form).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allowed {
    chromium: Option<String>,
    gecko: Option<String>,
}

impl Allowed {
    /// A missing, null or malformed value allows nothing (never `chrome-extension:///`).
    pub fn from_json(json: &str) -> Self {
        let Ok(ids) = serde_json::from_str::<ExtensionIds>(json) else {
            return Self::default();
        };
        let chromium = ids
            .chromium_id
            .filter(|id| is_chromium_id(id))
            .map(|id| format!("{CHROMIUM_SCHEME}//{id}/"));
        let gecko = ids
            .gecko_id
            .filter(|id| !id.is_empty() && !id.starts_with(CHROMIUM_SCHEME));
        Self { chromium, gecko }
    }

    /// Exact, case-sensitive match; no trimming, no trailing-slash variants.
    pub fn contains(&self, origin: &str) -> bool {
        [&self.chromium, &self.gecko]
            .into_iter()
            .flatten()
            .any(|allowed| allowed == origin)
    }
}

/// 32 chars a–p, the form Chromium derives from the public key.
fn is_chromium_id(id: &str) -> bool {
    id.len() == CHROMIUM_ID_LEN && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn compiled() -> &'static Allowed {
    static ALLOWED: OnceLock<Allowed> = OnceLock::new();
    ALLOWED.get_or_init(|| Allowed::from_json(EXTENSION_IDS))
}

/// True when `origin` (from [`origin_from_argv`]) is one of this build's extension IDs.
pub fn is_allowed(origin: &str) -> bool {
    compiled().contains(origin)
}

/// `argv` includes the exe path at 0. Chrome form: argv[1] is a `chrome-extension:` origin.
/// Firefox form: argv[2] is the gecko ID, never a `chrome-extension:` value (no cross-form match).
pub fn origin_from_argv(argv: &[String]) -> Option<&str> {
    let first = argv.get(1)?;
    if first.starts_with(CHROMIUM_SCHEME) {
        return Some(first);
    }
    argv.get(2)
        .map(String::as_str)
        .filter(|id| !id.starts_with(CHROMIUM_SCHEME))
}
