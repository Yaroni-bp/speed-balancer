//! The `Engine` handle: owns the store, channels, stats and the long-lived tasks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sb_core::api::{AppError, Settings, SettingsUpdateReq};
use sb_core::settings::endpoints::{HEALTH_INTERVAL, HEALTH_INTERVAL_DOWN, HEALTH_URLS};
use tokio::task::JoinHandle;
use url::Url;

use crate::channels::{self, Channels};
use crate::error::EngineError;
use crate::net::{Dialer, lock};
use crate::platform::{
    AppsPlatform, Autostart, EngineEvent, EventSink, LocalClock, NetPlatform, Shell, SystemMode,
};
use crate::stats::{self, Stats};
use crate::store::{SettingsFile, Store};
use crate::{
    caps, exclusions, handoff, http, ledger, queue, ratelimit, schedule, session, socks, torrent,
    usage,
};

/// Fallback adapter rescan when no change signal arrives (FR-001: ≤ 5 s).
const RESCAN_INTERVAL: Duration = Duration::from_secs(5);
/// One health request; shorter than the 4 s down interval so probes never pile up.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(4);
const STATS_TICK: Duration = Duration::from_secs(1);
/// Helper `stop` → `stopped` budget (P1-4: network back within 5 s).
const HELPER_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// The OS-facing implementations the engine runs on.
#[derive(Clone)]
pub struct Platform {
    pub net: Arc<dyn NetPlatform>,
    pub system: Arc<dyn SystemMode>,
    pub sink: Arc<dyn EventSink>,
    pub shell: Arc<dyn Shell>,
    /// Local wall clock for the schedule gate (D19).
    pub clock: Arc<dyn LocalClock>,
    /// The app's own HKCU Run value (D21).
    pub autostart: Arc<dyn Autostart>,
    /// Processes with connections and exe icons (L06 "Add app").
    pub apps: Arc<dyn AppsPlatform>,
}

/// Task intervals. Production values are fixed; only testkit builds may scale them down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub health: Duration,
    pub health_down: Duration,
    pub health_timeout: Duration,
    pub rescan: Duration,
    pub stats_tick: Duration,
    pub helper_stop: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            health: HEALTH_INTERVAL,
            health_down: HEALTH_INTERVAL_DOWN,
            health_timeout: HEALTH_TIMEOUT,
            rescan: RESCAN_INTERVAL,
            stats_tick: STATS_TICK,
            helper_stop: HELPER_STOP_TIMEOUT,
        }
    }
}

pub struct EngineConfig {
    /// `%LOCALAPPDATA%\com.speedbalancer.app\`.
    pub data_dir: PathBuf,
    /// Default: `sb_core::settings::endpoints::HEALTH_URLS`.
    pub health_endpoints: Vec<Url>,
    /// Settings used when settings.json is missing or corrupt (src-tauri fills downloadDir and language).
    pub defaults: Settings,
    timing: Timing,
}

impl EngineConfig {
    pub fn new(data_dir: PathBuf, defaults: Settings) -> Self {
        Self {
            data_dir,
            health_endpoints: HEALTH_URLS
                .iter()
                .filter_map(|u| Url::parse(u).ok())
                .collect(),
            defaults,
            timing: Timing::default(),
        }
    }

    /// Faster intervals for tests.
    #[cfg(any(test, feature = "testkit"))]
    pub fn with_timing(mut self, timing: Timing) -> Self {
        self.timing = timing;
        self
    }
}

pub struct Engine {
    pub(crate) platform: Platform,
    pub(crate) config: EngineConfig,
    pub(crate) store: Store,
    pub(crate) dialer: Dialer,
    pub(crate) channels: Channels,
    pub(crate) settings: Mutex<SettingsFile>,
    /// Multi-channel on/off (D14); driven by the session controller.
    combining: AtomicBool,
    pub(crate) stats: Stats,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    pub(crate) http: http::HttpState,
    pub(crate) queue: queue::QueueState,
    pub(crate) torrent: torrent::TorrentState,
    pub(crate) socks: socks::SocksState,
    pub(crate) session: session::SessionState,
    pub(crate) schedule: schedule::ScheduleState,
    pub(crate) handoff: handoff::HandoffState,
    // Iteration-3 handles, created once here so feature tasks only fill their own modules.
    pub(crate) rate_gates: ratelimit::RateGates,
    pub(crate) ledger: ledger::Ledger,
    pub(crate) caps: caps::Caps,
    pub(crate) exclusions: exclusions::Exclusions,
    // Iteration-4 handle (L09 categories are stateless and need none).
    #[allow(dead_code)] // first read by T069
    pub(crate) usage: usage::UsageService,
}

pub(crate) use sb_core::schedule::now_ms;

impl Engine {
    /// Loads the store; no task runs yet, so launch-time recovery can go first. Then call `start`.
    pub async fn new(platform: Platform, config: EngineConfig) -> Result<Arc<Self>, EngineError> {
        crate::net::install_crypto_provider();
        let store = Store::open(config.data_dir.clone()).await?;
        let settings = store.load_settings(&config.defaults).await;
        let launch = caps::load(&store, platform.clock.as_ref()).await;
        let prefs = launch.prefs;
        let session = session::SessionState::new(&settings);
        let rate_gates = ratelimit::RateGates::from_stored(&settings.settings.speed_limit, &prefs);
        let gate = schedule::compute(platform.clock.as_ref(), &settings.settings.schedule);
        let exclusions = exclusions::Exclusions::load(&store).await;
        let ledger = ledger::Ledger::default();
        let engine = Arc::new(Self {
            schedule: schedule::ScheduleState::new(gate),
            handoff: handoff::HandoffState::new(settings.last_contact_at),
            dialer: Dialer::new(platform.net.clone()),
            platform,
            config,
            store,
            channels: Channels::new(prefs),
            combining: AtomicBool::new(session::boots_active(&settings)),
            settings: Mutex::new(settings),
            stats: Stats::default(),
            tasks: Mutex::new(Vec::new()),
            http: Default::default(),
            queue: Default::default(),
            torrent: Default::default(),
            socks: socks::SocksState {
                tunnels: Arc::new(socks::Tunnels::with_ledger(ledger.clone())),
            },
            session,
            rate_gates,
            ledger,
            caps: launch.caps,
            exclusions,
            usage: usage::UsageService::default(),
        });
        engine.channels.registry().mark_lost_caps(launch.lost_caps);
        Ok(engine)
    }

    /// Starts the adapter monitor (first scan right away), the stats ticker and the download queue
    /// (which loads the saved list first).
    pub fn start(self: &Arc<Self>) {
        let watch = self.platform.net.watch();
        let monitor = tokio::spawn(channels::run_monitor(self.clone(), Some(watch)));
        let ticker = tokio::spawn(stats::run_ticker(self.clone()));
        let downloads = tokio::spawn(queue::run(self.clone()));
        self.tasks().extend([monitor, ticker, downloads]);
        self.tasks()
            .push(tokio::spawn(session::run_watcher(self.clone())));
        self.tasks()
            .push(tokio::spawn(session::run_exclusion_sync(self.clone())));
        self.tasks()
            .push(tokio::spawn(torrent::resume_at_launch(self.clone())));
        self.tasks()
            .push(tokio::spawn(torrent::run_incoming(self.clone())));
        self.tasks()
            .push(tokio::spawn(schedule::run_ticker(self.clone())));
        self.tasks()
            .push(tokio::spawn(handoff::run_ticker(self.clone())));
        self.tasks()
            .push(tokio::spawn(caps::run_ticker(self.clone())));
        self.tasks()
            .push(tokio::spawn(usage::run_ticker(self.clone())));
    }

    /// Stops every engine task (quit, or a restart in tests).
    pub fn shutdown(&self) {
        for task in self.tasks().drain(..) {
            task.abort();
        }
        self.channels.abort_all();
        self.http.abort_all();
        self.torrent.stop();
        // Cookies never outlive the run (FR-051).
        self.handoff.clear();
    }

    fn tasks(&self) -> std::sync::MutexGuard<'_, Vec<JoinHandle<()>>> {
        lock(&self.tasks)
    }

    pub(crate) fn settings_file(&self) -> std::sync::MutexGuard<'_, SettingsFile> {
        lock(&self.settings)
    }

    pub(crate) fn timing(&self) -> Timing {
        self.config.timing
    }

    pub(crate) fn emit(&self, event: EngineEvent) {
        self.session.observe(&event);
        self.torrent.incoming.observe(&event);
        self.platform.sink.emit(event);
    }

    pub fn dialer(&self) -> &Dialer {
        &self.dialer
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Multi-channel downloads on (App-only `active`) or off (one channel).
    pub fn combining(&self) -> bool {
        self.combining.load(Ordering::Relaxed)
    }

    pub fn set_combining(&self, on: bool) {
        self.combining.store(on, Ordering::Relaxed);
    }

    pub fn settings(&self) -> Settings {
        self.settings_file().settings.clone()
    }

    /// Read every tick by running downloads, so it copies one number instead of cloning `Settings`.
    pub(crate) fn connections_per_channel(&self) -> u8 {
        self.settings_file().settings.connections_per_channel
    }

    /// Validates the merged settings, saves them through the one settings writer, applies the speed
    /// limit (L11), closes incoming peers when they are off (even if the save failed), emits `settings:changed`, then re-evaluates the schedule gate at once.
    pub async fn update_settings(
        self: &Arc<Self>,
        req: SettingsUpdateReq,
    ) -> Result<Settings, AppError> {
        let written = self
            .write_settings(|file| {
                let next = file.settings.merged(&req)?;
                // Off and on again is how the user asks for another port when this one is taken.
                if !next.torrent_incoming && self.torrent.incoming.port_busy() {
                    file.torrent_port = None;
                }
                file.settings = next;
                Ok(())
            })
            .await?;
        let file = written.after;
        self.rate_gates
            .set_global(ratelimit::global_bps(&file.settings.speed_limit));
        if !file.settings.torrent_incoming {
            self.incoming_switched_off().await;
        }
        written.saved?;
        self.emit(EngineEvent::SettingsChanged(file.settings.clone()));
        self.schedule_evaluate(true).await;
        Ok(file.settings)
    }
}
