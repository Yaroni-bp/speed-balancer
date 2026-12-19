//! Launch order (PLAN T013): logging → leftover check → channels → schedule gate → queue → tray →
//! window (the engine's queue task applies the gate once before it starts anything).
//! The window is created hidden and shown unless this is an `--autostart` launch (D21).
//! The single-instance plugin is registered before all of this in `lib.rs`; the handoff pipe follows
//! the engine at once (answering needs it; the host retries the connect for up to 5 s).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use sb_core::api::{AppNotice, Incoming, Settings};
use sb_engine::{Engine, EngineConfig, Platform};
use tauri::webview::WebviewWindowBuilder;
use tauri::{App, Manager, Url};

use crate::MAIN_WINDOW;
use crate::events::TauriSink;
use crate::platform::{WinApps, WinAutostart, WinClock, WinNet, WinShell, WinSystem};
use crate::state::AppState;
use crate::{autostart, handoff_pipe, i18n, logging, tray};

pub fn setup(app: &mut App) -> anyhow::Result<()> {
    let data_dir = app.path().app_local_data_dir().context("no app data dir")?;
    logging::init(&data_dir);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    let defaults = default_settings(app);
    let sink = Arc::new(TauriSink::new(app.handle().clone(), defaults.language));
    let system = Arc::new(WinSystem::new());
    let platform = Platform {
        net: Arc::new(WinNet::default()),
        system: system.clone(),
        sink: sink.clone(),
        shell: Arc::new(WinShell),
        clock: Arc::new(WinClock),
        autostart: Arc::new(WinAutostart),
        apps: Arc::new(WinApps),
    };
    let config = EngineConfig::new(data_dir, defaults);
    let (engine, notices) = tauri::async_runtime::block_on(launch_engine(platform, config))?;
    handoff_pipe::spawn(engine.clone());
    if let Some(dir) = exe_dir() {
        engine.set_exe_dir(dir);
    }
    system.attach(&engine);
    tauri::async_runtime::spawn(autostart::repair_at_launch(engine.clone()));
    let settings = engine.settings();
    sink.set_language(settings.language);
    let session_on = tray::is_on(engine.session().state);
    let args = autostart::launch_args();
    app.manage(AppState::new(engine, notices, first_launch_incoming(&args)));
    let tray = tray::build(app, settings.language, session_on)?;
    app.manage(tray);
    create_window(app, !autostart::is_autostart_launch(&args))
}

/// Engine first, then the read-only leftover check (before any channel or download task),
/// then the monitor, ticker and queue. Inside the runtime: `start` spawns tasks.
async fn launch_engine(
    platform: Platform,
    config: EngineConfig,
) -> anyhow::Result<(Arc<Engine>, Vec<AppNotice>)> {
    let engine = Engine::new(platform, config).await?;
    let notices = engine.recover_at_launch().await;
    engine.start();
    Ok((engine, notices))
}

/// The running exe's folder (`extensionDirs` lives under it); never argv[0].
fn exe_dir() -> Option<PathBuf> {
    let exe = autostart::own_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

/// First-run settings: the user's Downloads folder and the Windows UI language.
fn default_settings(app: &App) -> Settings {
    let download_dir = app
        .path()
        .download_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Settings {
        language: i18n::os_language(),
        download_dir,
        ..Settings::default()
    }
}

/// Links, magnets and `.torrent` paths from this launch's command line (validated, never acted on).
fn first_launch_incoming(args: &[OsString]) -> Vec<Incoming> {
    // Non-Unicode argv items cannot be valid links or paths, so they are skipped.
    let args: Vec<String> = args
        .iter()
        .filter_map(|a| a.to_str().map(str::to_owned))
        .collect();
    sb_core::input::parse_incoming(&args)
}

/// Built here, not from config at startup, so it exists only after the engine and has the navigation guard.
/// The config has `visible: false`; an `--autostart` launch leaves it in the tray.
fn create_window(app: &App, show: bool) -> anyhow::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .cloned()
        .context("main window config missing")?;
    let window = WebviewWindowBuilder::from_config(app.handle(), &config)?
        .on_navigation(is_app_url)
        .build()?;
    if show {
        window.show()?;
    }
    Ok(())
}

/// Only the bundled UI's exact origin (Tauri 2 on Windows: `http://tauri.localhost`, no port);
/// other ports, schemes and hosts miss Tauri's local filter and would reach the network.
fn is_app_url(url: &Url) -> bool {
    let no_userinfo = url.username().is_empty() && url.password().is_none();
    url.scheme() == APP_SCHEME
        && url.host_str() == Some(APP_HOST)
        && url.port().is_none()
        && no_userinfo
}

const APP_SCHEME: &str = "http";
const APP_HOST: &str = "tauri.localhost";
