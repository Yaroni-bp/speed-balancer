// Declaring the app commands makes them permission-gated: a command not allowed in
// capabilities/main.json is refused (deny by default, SECURITY T013).
const COMMANDS: &[&str] = &[
    "app_bootstrap",
    "app_quit",
    "channel_select",
    "session_start",
    "session_stop",
    "session_set_balancing",
    "network_restore",
    "link_probe",
    "torrent_inspect",
    "torrent_inspect_cancel",
    "download_add",
    "download_pause",
    "download_resume",
    "download_retry",
    "download_remove",
    "download_open",
    "settings_update",
    "download_details",
    "download_focus",
    "download_bulk",
    "download_start_now",
    "torrent_seed_start",
    "torrent_seed_stop",
    "autostart_get",
    "autostart_set",
    "system_open",
    "extension_open_folder",
    "handoff_discard",
    "channel_set_limit",
    "channel_set_role",
    "channel_set_cap",
    "channel_cap_reset",
    "exclusions_list",
    "exclusion_add",
    "exclusion_remove",
    "apps_with_connections",
    "stats_history",
    "stats_clear",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    let attributes = tauri_build::Attributes::new().app_manifest(manifest);
    if let Err(e) = tauri_build::try_build(attributes) {
        panic!("tauri-build failed: {e:#}");
    }
}
