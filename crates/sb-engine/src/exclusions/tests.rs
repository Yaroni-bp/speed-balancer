//! `exclusions.json` through the store (R1/F2, SEC-T049 M1): corrupt → quarantined, unreadable →
//! frozen and never overwritten, a normal add persists.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use sb_core::api::ExclusionPathReq;

use crate::engine::Engine;
use crate::testkit::Testkit;

const GAME: &str = r"C:\Games\game.exe";
const TOOL: &str = r"D:\Tools\tool.exe";
/// One byte over the store's 4 MiB read cap.
const OVERSIZED: usize = 4 * 1024 * 1024 + 1;

fn file(kit: &Testkit) -> PathBuf {
    kit.data_dir.path().join("exclusions.json")
}

fn corrupt_file(kit: &Testkit) -> PathBuf {
    kit.data_dir.path().join("exclusions.json.corrupt")
}

/// Testkit whose data dir holds `body` as exclusions.json, and an engine loaded from it (not started).
async fn engine_with(body: &[u8]) -> (Testkit, Arc<Engine>) {
    let kit = Testkit::start(0).await.unwrap();
    fs::write(file(&kit), body).unwrap();
    let engine = Engine::new(kit.platform(), kit.config()).await.unwrap();
    (kit, engine)
}

fn req(path: &str) -> ExclusionPathReq {
    ExclusionPathReq {
        path: path.to_owned(),
    }
}

async fn listed(engine: &Engine) -> Vec<String> {
    let apps = engine.exclusions_list().await.unwrap();
    apps.into_iter().map(|app| app.path).collect()
}

#[tokio::test]
async fn a_corrupt_file_is_moved_aside_and_the_list_loads_empty() {
    let (kit, engine) = engine_with(b"{not json").await;
    assert!(listed(&engine).await.is_empty());
    assert!(!file(&kit).exists());
    assert_eq!(fs::read(corrupt_file(&kit)).unwrap(), b"{not json");
}

#[tokio::test]
async fn an_unreadable_file_loads_empty_and_an_add_never_overwrites_it() {
    let body = vec![b' '; OVERSIZED];
    let (kit, engine) = engine_with(&body).await;
    assert!(listed(&engine).await.is_empty());
    // Until T084 a refused save still returns Ok (SEC-T054 L1).
    engine.exclusion_add(req(GAME)).await.unwrap();
    engine.exclusion_remove(req(GAME)).await.unwrap();
    // Not assert_eq: a failure would print 4 MiB.
    assert!(fs::read(file(&kit)).unwrap() == body, "file changed");
    assert!(!corrupt_file(&kit).exists());
}

#[tokio::test]
async fn one_bad_entry_is_dropped_and_the_file_is_not_quarantined() {
    let body = format!(
        r#"{{"version":1,"apps":[{{"path":{},"name":"tool.exe"}},{{"path":5,"name":"bad.exe"}},{{"path":{},"name":"game.exe"}}]}}"#,
        serde_json::to_string(TOOL).unwrap(),
        serde_json::to_string(GAME).unwrap()
    );
    let (kit, engine) = engine_with(body.as_bytes()).await;
    assert_eq!(listed(&engine).await, vec![TOOL, GAME]);
    assert_eq!(fs::read(file(&kit)).unwrap(), body.as_bytes());
    assert!(!corrupt_file(&kit).exists());
}

#[tokio::test]
async fn a_stored_list_loads_in_order_and_an_add_persists() {
    let body = format!(
        r#"{{"version":1,"apps":[{{"path":{},"name":"tool.exe"}}]}}"#,
        serde_json::to_string(TOOL).unwrap()
    );
    let (kit, engine) = engine_with(body.as_bytes()).await;
    assert_eq!(listed(&engine).await, vec![TOOL]);
    engine.exclusion_add(req(GAME)).await.unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(file(&kit)).unwrap()).unwrap();
    assert_eq!(stored["version"], 1);
    assert_eq!(stored["apps"][0]["path"], TOOL);
    assert_eq!(stored["apps"][1]["path"], GAME);
    assert_eq!(stored["apps"][1]["name"], "game.exe");
}
