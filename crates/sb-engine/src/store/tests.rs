use std::fs;

use sb_core::api::{DownloadKind, DownloadState, Schedule, Settings, Theme};

use super::*;
use crate::testkit::TempDir;

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// channels.json as the engine sees it: the stored file, or defaults when missing or lost.
pub(super) async fn load_channels(store: &Store) -> ChannelsFile {
    store
        .load_channels_status()
        .await
        .found()
        .unwrap_or_default()
}

fn record(id: &str) -> DownloadRecord {
    DownloadRecord {
        version: STORE_VERSION,
        id: id.to_owned(),
        kind: DownloadKind::Http,
        url: "https://cdn.example.test/a.iso?token=s3cr3t".to_owned(),
        final_url: None,
        file_name: "a.iso".to_owned(),
        save_dir: "C:\\Downloads".to_owned(),
        part_path: "C:\\Downloads\\a.iso.sbpart".to_owned(),
        size_bytes: Some(100),
        validators: ValidatorsRecord::default(),
        state: DownloadState::Paused,
        done_ranges: vec![[0, 10], [20, 30]],
        channel_ids: Vec::new(),
        single_channel_reason: None,
        notice: None,
        error: None,
        torrent: None,
        added_at: 1,
        completed_at: None,
        file_id: None,
        wait_reason: None,
        start_now: false,
        from_browser: false,
        category: None,
        mirrors: Vec::new(),
    }
}

#[test]
fn atomic_write_replaces_content_and_leaves_no_temp_files() {
    let dir = TempDir::new("atomic");
    let path = dir.path().join("x.json");
    atomic_write(&path, b"old").unwrap();
    atomic_write(&path, b"new").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(names(dir.path()), vec!["x.json"]);
}

#[test]
fn failed_atomic_write_keeps_the_previous_file() {
    let dir = TempDir::new("atomic-fail");
    let path = dir.path().join("x.json");
    atomic_write(&path, b"old").unwrap();
    // A directory in the target's place makes the final rename fail after the temp file was written.
    let blocked = dir.path().join("blocked");
    fs::create_dir_all(blocked.join("child")).unwrap();
    assert!(atomic_write(&blocked, b"new").is_err());
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(names(dir.path()), vec!["blocked", "x.json"]);
}

#[tokio::test]
async fn corrupt_or_foreign_files_are_moved_aside_and_defaults_load() {
    let dir = TempDir::new("corrupt");
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    let defaults = Settings::default();
    let cases: [&[u8]; 4] = [
        b"{not json",
        br#"{"version":2,"settings":{"language":"uk","theme":"light","downloadDir":"","mode":"appOnly","balancing":"compatible","maxActiveDownloads":3,"keepSeeding":false},"sessionWasActive":false}"#,
        br#"{"version":1,"settings":{"language":"uk","theme":"light","downloadDir":"","mode":"appOnly","balancing":"compatible","maxActiveDownloads":11,"keepSeeding":false},"sessionWasActive":false}"#,
        br#"{"version":1,"isAdmin":true}"#,
    ];
    for bytes in cases {
        fs::write(dir.path().join(SETTINGS_FILE), bytes).unwrap();
        let loaded = store.load_settings(&defaults).await;
        assert_eq!(loaded, SettingsFile::new(defaults.clone()));
        assert!(!dir.path().join(SETTINGS_FILE).exists());
        assert_eq!(
            fs::read(dir.path().join("settings.json.corrupt")).unwrap(),
            bytes
        );
    }
}

/// R2 strictness: a date the old parser took (sign, 4th part) now takes the corrupt path (fail closed).
#[tokio::test]
async fn a_loose_caps_date_quarantines_caps_json() {
    let dir = TempDir::new("caps-date");
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    for loose in ["2024-01-1-", "+202-01-01"] {
        let body = format!(
            r#"{{"version":1,"channels":{{"{{00000000-0000-4000-8000-000000000001}}":{{"usedBytes":5,"periodStart":"{loose}"}}}}}}"#
        );
        fs::write(dir.path().join(CAPS_FILE), body).unwrap();
        assert_eq!(store.load_caps().await, Loaded::Quarantined, "{loose}");
        assert!(dir.path().join("caps.json.corrupt").exists());
    }
}

#[tokio::test]
async fn settings_and_channels_round_trip() {
    let dir = TempDir::new("roundtrip");
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    let mut file = SettingsFile::new(Settings::default());
    file.settings.theme = Theme::Light;
    file.session_was_active = false;
    store.save_settings(&file).await.unwrap();
    assert_eq!(store.load_settings(&Settings::default()).await, file);
    let mut prefs = ChannelsFile::default();
    let prefs_entry = ChannelPrefs {
        selected: false,
        color_index: 3,
        ..ChannelPrefs::default()
    };
    prefs
        .channels
        .insert("{00000000-0000-4000-8000-000000000001}".into(), prefs_entry);
    store.save_channels(&prefs).await.unwrap();
    assert_eq!(load_channels(&store).await, prefs);
}

#[tokio::test]
async fn download_records_keep_ids_inside_the_dir() {
    let dir = TempDir::new("downloads");
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    let id = crate::ids::uuid_v4().unwrap();
    store.save_download(&record(&id)).await.unwrap();
    assert!(matches!(
        store.save_download(&record("../../evil")).await,
        Err(EngineError::InvalidInput("id"))
    ));
    let other = crate::ids::uuid_v4().unwrap();
    let mut bad = record(&other);
    bad.done_ranges = vec![[5, 5]];
    store.save_download(&bad).await.unwrap();
    let loaded = store.load_downloads().await;
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0] == record(&id));
    assert!(
        dir.path()
            .join(DOWNLOADS_DIR)
            .join(format!("{other}.json.corrupt"))
            .exists()
    );
    assert!(!format!("{:?}", loaded[0]).contains("s3cr3t"));
    store.remove_download(&id).await.unwrap();
    assert!(store.load_downloads().await.is_empty());
}

#[test]
fn next_color_takes_the_lowest_free_slot_then_wraps() {
    let mut prefs = ChannelsFile::default();
    for n in 0..9u8 {
        let color_index = prefs.next_color();
        assert_eq!(color_index, n % COLOR_SLOTS);
        let id = format!("{{00000000-0000-4000-8000-{n:012x}}}");
        prefs.channels.insert(
            id,
            ChannelPrefs {
                selected: true,
                color_index,
                ..ChannelPrefs::default()
            },
        );
    }
    prefs.channels.retain(|_, p| p.color_index != 2);
    assert_eq!(prefs.next_color(), 2);
}

/// Iteration-1 files, written by hand so no v2 field is present.
const V1_SETTINGS: &str = r#"{"version":1,"settings":{"language":"en","theme":"light","downloadDir":"C:\\Downloads","mode":"appOnly","balancing":"compatible","maxActiveDownloads":3,"keepSeeding":true},"sessionWasActive":false}"#;
const V1_HTTP_ID: &str = "00000000-0000-4000-8000-0000000000a1";
const V1_HTTP: &str = r#"{"version":1,"id":"00000000-0000-4000-8000-0000000000a1","kind":"http","url":"https://cdn.example.test/a.iso","fileName":"a.iso","saveDir":"C:\\Downloads","partPath":"C:\\Downloads\\a.iso.sbpart","sizeBytes":100,"state":"paused","doneRanges":[[0,10]],"channelIds":[],"addedAt":1,"completedAt":null}"#;
const V1_TORRENT_ID: &str = "00000000-0000-4000-8000-0000000000a2";
const V1_TORRENT: &str = r#"{"version":1,"id":"00000000-0000-4000-8000-0000000000a2","kind":"torrent","url":"magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567","fileName":"Set","saveDir":"C:\\Downloads","partPath":"C:\\Downloads\\Set","sizeBytes":10,"state":"seeding","doneRanges":[],"channelIds":[],"torrent":{"infoHash":"0123456789abcdef0123456789abcdef01234567","fileIndexes":[0]},"addedAt":1,"completedAt":2}"#;

#[tokio::test]
async fn v1_files_load_with_v2_defaults() {
    let dir = TempDir::new("v1-load");
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    fs::write(dir.path().join(SETTINGS_FILE), V1_SETTINGS).unwrap();
    let downloads = dir.path().join(DOWNLOADS_DIR);
    fs::write(downloads.join(format!("{V1_HTTP_ID}.json")), V1_HTTP).unwrap();
    fs::write(downloads.join(format!("{V1_TORRENT_ID}.json")), V1_TORRENT).unwrap();

    let settings = store.load_settings(&Settings::default()).await;
    assert!(settings.settings.keep_seeding && !settings.session_was_active);
    assert_eq!(settings.settings.schedule, Schedule::default());
    assert!(!settings.settings.schedule.enabled);

    let mut loaded = store.load_downloads().await;
    loaded.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(loaded.len(), 2, "both v1 records load");
    for rec in &loaded {
        let summary = crate::queue::summary(rec);
        let v2 = (summary.wait_reason, summary.start_now, summary.from_browser);
        assert_eq!(v2, (None, false, false));
    }
    let torrent = loaded[1].torrent.as_ref().unwrap();
    assert_eq!((torrent.uploaded_bytes, torrent.seed_wanted), (0, false));
}
