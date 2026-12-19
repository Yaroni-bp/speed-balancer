//! Iteration-3 store fields: v2 files load with defaults; bad limits fall back; bad caps fail closed (R43).
//! Iteration-4 fields: v3 files load with defaults.

use std::fs;

use sb_core::api::{Categories, CategoryId, ChannelRole, DataCapSetting, Settings, SpeedLimit};

use super::tests::load_channels;
use super::*;
use crate::testkit::TempDir;

const ID_A: &str = "{00000000-0000-4000-8000-000000000001}";
const ID_B: &str = "{00000000-0000-4000-8000-000000000002}";
const ID_C: &str = "{00000000-0000-4000-8000-000000000003}";

/// Iteration-2 files, written by hand so no v3 field is present.
const V2_SETTINGS: &str = r#"{"version":1,"settings":{"language":"en","theme":"light","downloadDir":"C:\\Downloads","mode":"appOnly","balancing":"compatible","maxActiveDownloads":3,"keepSeeding":true,"schedule":{"enabled":true,"days":[1],"startMin":60,"stopMin":420}},"sessionWasActive":false,"lastContactAt":5}"#;
const V2_CHANNELS: &str = r#"{"version":1,"channels":{"{00000000-0000-4000-8000-000000000001}":{"selected":true,"colorIndex":2}}}"#;

async fn store_with(name: &str, file: &str, body: &str) -> (TempDir, Store) {
    let dir = TempDir::new(name);
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    fs::write(dir.path().join(file), body).unwrap();
    (dir, store)
}

#[tokio::test]
async fn v2_files_load_with_v3_defaults() {
    let (_dir, store) = store_with("v2-settings", SETTINGS_FILE, V2_SETTINGS).await;
    let settings = store.load_settings(&Settings::default()).await;
    assert!(settings.settings.keep_seeding && settings.settings.schedule.enabled);
    assert_eq!(settings.last_contact_at, Some(5));
    assert_eq!(settings.settings.speed_limit, SpeedLimit::default());

    let (_dir, store) = store_with("v2-channels", CHANNELS_FILE, V2_CHANNELS).await;
    let prefs = load_channels(&store).await.channels[ID_A];
    assert!(prefs.selected);
    assert_eq!(prefs.color_index, 2);
    assert_eq!(
        (prefs.limit_bps, prefs.role, prefs.cap),
        (None, ChannelRole::Main, CapPref::Off)
    );
}

#[tokio::test]
async fn out_of_range_speed_limit_falls_back_without_dropping_the_file() {
    let body = V2_SETTINGS.replace(
        r#""keepSeeding":true,"#,
        r#""keepSeeding":true,"speedLimit":{"enabled":true,"bytesPerSec":5},"#,
    );
    let (dir, store) = store_with("bad-limit", SETTINGS_FILE, &body).await;
    let settings = store.load_settings(&Settings::default()).await;
    assert_eq!(settings.settings.speed_limit, SpeedLimit::default());
    assert!(settings.settings.keep_seeding, "other settings kept");
    assert!(!dir.path().join("settings.json.corrupt").exists());
}

fn channels_body(entries: &[(&str, &str)]) -> String {
    let inner: Vec<String> = entries
        .iter()
        .map(|(id, extra)| format!(r#""{id}":{{"selected":true,"colorIndex":0{extra}}}"#))
        .collect();
    format!(r#"{{"version":1,"channels":{{{}}}}}"#, inner.join(","))
}

#[tokio::test]
async fn channel_limits_and_caps_load_per_field() {
    let body = channels_body(&[
        (
            ID_A,
            r#","limitBps":99999,"role":"backup","cap":{"capBytes":200000000,"resetDay":15}"#,
        ),
        (
            ID_B,
            r#","limitBps":1000000,"cap":{"capBytes":5,"resetDay":1}"#,
        ),
        (ID_C, r#","cap":"garbage""#),
    ]);
    let (dir, store) = store_with("v3-channels", CHANNELS_FILE, &body).await;
    let file = load_channels(&store).await;
    assert!(!dir.path().join("channels.json.corrupt").exists());
    let a = file.channels[ID_A];
    assert_eq!((a.limit_bps, a.role), (None, ChannelRole::Backup));
    let setting = DataCapSetting {
        cap_bytes: 200_000_000,
        reset_day: 15,
    };
    assert_eq!(a.cap, CapPref::Set(setting));
    let b = file.channels[ID_B];
    assert_eq!((b.limit_bps, b.cap), (Some(1_000_000), CapPref::Invalid));
    assert_eq!(file.channels[ID_C].cap, CapPref::Invalid);
}

#[tokio::test]
async fn invalid_cap_survives_a_save() {
    let body = channels_body(&[(ID_A, r#","cap":{"capBytes":"x","resetDay":40}"#)]);
    let (_dir, store) = store_with("cap-save", CHANNELS_FILE, &body).await;
    let file = load_channels(&store).await;
    assert_eq!(file.channels[ID_A].cap, CapPref::Invalid);
    store.save_channels(&file).await.unwrap();
    assert_eq!(load_channels(&store).await, file);
}

const V3_RECORD_ID: &str = "00000000-0000-4000-8000-0000000000b1";
/// An iteration-3 download record (v2 fields, no `category`).
const V3_RECORD: &str = r#"{"version":1,"id":"00000000-0000-4000-8000-0000000000b1","kind":"http","url":"https://cdn.example.test/clip.mp4","fileName":"clip.mp4","saveDir":"C:\\Downloads","partPath":"C:\\Downloads\\clip.mp4.sbpart","sizeBytes":100,"state":"paused","doneRanges":[[0,10]],"channelIds":[],"addedAt":1,"completedAt":null,"startNow":true,"fromBrowser":true}"#;

#[tokio::test]
async fn v3_files_load_with_v4_defaults() {
    let body = V2_SETTINGS.replace(
        r#""keepSeeding":true,"#,
        r#""keepSeeding":true,"speedLimit":{"enabled":true,"bytesPerSec":2000000},"#,
    );
    let (dir, store) = store_with("v3-settings", SETTINGS_FILE, &body).await;
    let settings = store.load_settings(&Settings::default()).await;
    assert!(settings.settings.speed_limit.enabled && settings.settings.keep_seeding);
    assert_eq!(settings.settings.categories, Categories::default());
    assert!(!dir.path().join("settings.json.corrupt").exists());

    let record_file = dir
        .path()
        .join(DOWNLOADS_DIR)
        .join(format!("{V3_RECORD_ID}.json"));
    fs::write(&record_file, V3_RECORD).unwrap();
    let loaded = store.load_downloads().await;
    assert_eq!(loaded.len(), 1, "the v3 record loads");
    assert_eq!(loaded[0].category, None);
    let summary = crate::queue::summary(&loaded[0]);
    assert_eq!(summary.category, CategoryId::Other);
    assert!(summary.start_now && summary.from_browser);
    // A missing category stays missing on save, so T070 can still derive it from the name.
    store.save_download(&loaded[0]).await.unwrap();
    assert!(
        !fs::read_to_string(&record_file)
            .unwrap()
            .contains("category")
    );
    // The loaders derive it from the name with the current lists (T070).
    let mut derived = loaded[0].clone();
    derived.derive_category(&settings.settings.categories);
    assert_eq!(crate::queue::summary(&derived).category, CategoryId::Video);
}
