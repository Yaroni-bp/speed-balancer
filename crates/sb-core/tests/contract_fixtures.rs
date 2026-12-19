//! Drift guard for contracts/: every fixture deserializes into its Rust type
//! (unknown fields rejected) and serializes back to the same JSON.

use std::fs;
use std::path::PathBuf;

use sb_core::api::{
    AddSource, AppError, Bootstrap, BulkResult, Categories, DownloadDetails, ExcludedApp,
    ExtensionBrowser, ExtensionFolderReq, Incoming, LinkProbeResult, Settings, StatsHistoryReq,
    StatsRange, StatsTick, TorrentMeta, TorrentSource, UsageHistory,
};
use sb_core::handoff::{AppReply, ExtToHost, HostMsg, HostToExt};
use sb_core::ipc::{AppMsg, HelperMsg};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Fixtures listed in contracts/README.md (v4).
const FIXTURE_COUNT: usize = 18;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/fixtures")
}

fn round_trip<T: DeserializeOwned + Serialize>(original: &Value) {
    let typed: T = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(&serde_json::to_value(&typed).unwrap(), original);
}

fn check_fixture(name: &str, value: &Value) -> bool {
    match name {
        "bootstrap.json" => round_trip::<Bootstrap>(value),
        "stats-tick.json" => round_trip::<StatsTick>(value),
        "helper-start.json" | "helper-set-exclusions.json" => round_trip::<AppMsg>(value),
        "helper-pong.json" => round_trip::<HelperMsg>(value),
        "excluded-apps.json" => round_trip::<Vec<ExcludedApp>>(value),
        "download-details.json" => round_trip::<DownloadDetails>(value),
        "bulk-result.json" => round_trip::<BulkResult>(value),
        "nm-handoff.json" => round_trip::<ExtToHost>(value),
        "nm-accepted.json" => round_trip::<HostToExt>(value),
        "pipe-handoff.json" => round_trip::<HostMsg>(value),
        "pipe-refused.json" => round_trip::<AppReply>(value),
        "link-probe.json" => round_trip::<LinkProbeResult>(value),
        "torrent-meta.json" => round_trip::<TorrentMeta>(value),
        "usage-history-7d.json"
        | "usage-history-30d.json"
        | "usage-history-12m.json"
        | "usage-history-empty.json" => round_trip::<UsageHistory>(value),
        _ => return false,
    }
    true
}

#[test]
fn every_fixture_round_trips() {
    let mut checked = 0;
    for entry in fs::read_dir(fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            check_fixture(&name, &value),
            "fixture {name} has no Rust type mapped"
        );
        checked += 1;
    }
    assert_eq!(checked, FIXTURE_COUNT, "contracts/fixtures incomplete");
}

#[test]
fn unknown_fields_are_rejected() {
    let path = fixtures_dir().join("bootstrap.json");
    let mut value: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    value["settings"]["isAdmin"] = json!(true);
    assert!(serde_json::from_value::<Bootstrap>(value).is_err());
    let extra = json!({ "code": "internal", "stack": "x" });
    assert!(serde_json::from_value::<AppError>(extra).is_err());
    let tagged = json!({ "kind": "http", "token": "t", "fileIndexes": [1] });
    assert!(serde_json::from_value::<AddSource>(tagged).is_err());
}

#[test]
fn tagged_unions_use_contract_names() {
    let source = json!({ "kind": "torrent", "token": "t", "fileIndexes": [0, 2] });
    let parsed: AddSource = serde_json::from_value(source.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), source);
    let file = json!({ "kind": "file", "path": "C:\\a.torrent" });
    assert!(serde_json::from_value::<TorrentSource>(file).is_ok());
    let incoming = Incoming::TorrentFile {
        path: "C:\\a.torrent".into(),
    };
    assert_eq!(
        serde_json::to_value(incoming).unwrap()["kind"],
        "torrentFile"
    );
}

#[test]
fn settings_range_types_reject_bad_numbers() {
    let mut value = serde_json::to_value(Settings::default()).unwrap();
    value["maxActiveDownloads"] = json!(300);
    assert!(serde_json::from_value::<Settings>(value.clone()).is_err());
    value["maxActiveDownloads"] = json!(2.5);
    assert!(serde_json::from_value::<Settings>(value).is_err());
}

fn fixture(name: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(fixtures_dir().join(name)).unwrap()).unwrap()
}

#[test]
fn handoff_messages_reject_wrong_shape() {
    let mut other_version = fixture("nm-handoff.json");
    other_version["v"] = json!(2);
    assert!(serde_json::from_value::<ExtToHost>(other_version).is_err());
    let mut extra = fixture("nm-handoff.json");
    extra["exec"] = json!("x");
    assert!(serde_json::from_value::<ExtToHost>(extra).is_err());
    // The pipe message carries no `v`, and unit-like messages take no fields.
    let mut with_v = fixture("pipe-handoff.json");
    with_v["v"] = json!(1);
    assert!(serde_json::from_value::<HostMsg>(with_v).is_err());
    assert!(serde_json::from_value::<HostMsg>(json!({ "type": "ping", "x": 1 })).is_err());
    assert!(serde_json::from_value::<ExtToHost>(json!({ "type": "ping" })).is_err());
    assert!(serde_json::from_value::<ExtToHost>(json!({ "v": 1, "type": "exec" })).is_err());
    let unavailable = json!({ "type": "refused", "id": null, "reason": "appUnavailable" });
    assert!(serde_json::from_value::<AppReply>(unavailable).is_err());
}

#[test]
fn handoff_debug_hides_secrets() {
    let msg: HostMsg = serde_json::from_value(fixture("pipe-handoff.json")).unwrap();
    let shown = format!("{msg:?}");
    for secret in ["synthetic-test-value", "example.org", "Mozilla"] {
        assert!(!shown.contains(secret), "Debug leaks {secret}");
    }
    let msg: ExtToHost = serde_json::from_value(fixture("nm-handoff.json")).unwrap();
    assert!(!format!("{msg:?}").contains("synthetic-test-value"));
}

#[test]
fn v4_names_match_the_contract() {
    for (wire, range) in [
        ("7d", StatsRange::Days7),
        ("30d", StatsRange::Days30),
        ("12m", StatsRange::Months12),
    ] {
        let req: StatsHistoryReq = serde_json::from_value(json!({ "range": wire })).unwrap();
        assert_eq!(req.range, range);
    }
    assert!(serde_json::from_value::<StatsHistoryReq>(json!({ "range": "1y" })).is_err());
    assert!(serde_json::from_value::<StatsHistoryReq>(json!({ "range": "7d", "x": 1 })).is_err());
    let folder: ExtensionFolderReq =
        serde_json::from_value(json!({ "browser": "firefox" })).unwrap();
    assert_eq!(folder.browser, ExtensionBrowser::Firefox);
}

/// The fixture uses the built-in lists, so the Rust table must match them (the video folder is an override).
#[test]
fn default_categories_match_the_built_in_lists() {
    let mut stored: Categories =
        serde_json::from_value(fixture("bootstrap.json")["settings"]["categories"].clone())
            .unwrap();
    stored.sort_by_type = false;
    stored.items.video.folder = None;
    assert_eq!(stored, Categories::default());
    let mut v3 = fixture("bootstrap.json")["settings"].clone();
    v3.as_object_mut().unwrap().remove("categories");
    let loaded: Settings = serde_json::from_value(v3).unwrap();
    assert_eq!(loaded.categories, Categories::default());
}
