//! Session controller (App-only / System-wide, D14) and crash recovery (FR-016..FR-020). Only
//! `session_start(systemWide)` and `network_restore` may elevate (D7); launch, watcher and lost helper never do.

mod machine;
mod recovery;
mod specs;
mod system;

use std::sync::{Arc, Mutex, MutexGuard};

use sb_core::api::{AppError, ChannelId, SessionMode};
use sb_core::flow::weights::WeightEstimator;
use tokio::sync::Notify;

use crate::engine::Engine;
use crate::error::EngineError;
use crate::net::lock;
use crate::platform::EngineEvent;
use crate::store::SettingsFile;
use machine::Core;
pub(crate) use system::run_exclusion_sync;

/// Session state held by `Engine`.
pub(crate) struct SessionState {
    core: Mutex<Core>,
    /// Serializes start/stop/update/balancing/restore against the channel watcher.
    op: tokio::sync::Mutex<()>,
    /// Woken on every `channels:changed` and, while System-wide runs, on every rate sample.
    changed: Notify,
    /// System-wide weights from this session's own traffic (D28); replaced at every session start.
    weights: Mutex<WeightEstimator>,
    /// Held across edit + save of settings.json, so saves land in edit order (one writer).
    settings_write: tokio::sync::Mutex<()>,
}

/// One settings.json edit: the file before and after, and whether the save worked.
pub(crate) struct SettingsEdit {
    pub before: SettingsFile,
    pub after: SettingsFile,
    pub saved: Result<(), EngineError>,
}

/// App-only comes back on when it was on at quit; System-wide never comes back by itself (FR-016).
pub(crate) fn boots_active(file: &SettingsFile) -> bool {
    file.session_was_active && file.settings.mode == SessionMode::AppOnly
}

impl SessionState {
    pub(crate) fn new(file: &SettingsFile) -> Self {
        Self {
            core: Mutex::new(Core::at_launch(file.settings.mode, boots_active(file))),
            op: tokio::sync::Mutex::new(()),
            changed: Notify::new(),
            weights: Mutex::new(WeightEstimator::new()),
            settings_write: tokio::sync::Mutex::new(()),
        }
    }

    /// Short access; never held across an await.
    fn core(&self) -> MutexGuard<'_, Core> {
        lock(&self.core)
    }

    pub(crate) fn blocks_incoming(&self) -> bool {
        self.core().blocks_incoming()
    }

    /// Short access; never held across an await.
    fn weights(&self) -> MutexGuard<'_, WeightEstimator> {
        lock(&self.weights)
    }

    /// Called for every outgoing engine event: channel changes wake the watcher.
    pub(crate) fn observe(&self, event: &EngineEvent) {
        if let EngineEvent::ChannelsChanged(_) = event {
            self.changed.notify_one();
        }
    }

    /// One-second adapter rx rates from the stats ticker. Counted only while System-wide runs; the
    /// watcher then decides whether the weights need a resend.
    pub(crate) fn feed_rates(&self, rates: &[(ChannelId, u64)]) {
        if self.feed(rates) {
            self.changed.notify_one();
        }
    }

    /// `false` (nothing counted) unless System-wide runs.
    fn feed(&self, rates: &[(ChannelId, u64)]) -> bool {
        if !self.core().system_running() {
            return false;
        }
        let mut weights = self.weights();
        for (id, bps) in rates {
            weights.feed(id, *bps);
        }
        true
    }
}

impl Engine {
    /// The only settings.json writer (settings update, session prefs, browser contact): the edit, the
    /// snapshot and the save run under one lock. A rejected edit changes nothing; an unchanged file is not saved.
    pub(crate) async fn write_settings(
        &self,
        edit: impl FnOnce(&mut SettingsFile) -> Result<(), AppError>,
    ) -> Result<SettingsEdit, AppError> {
        let _write = self.session.settings_write.lock().await;
        let (before, after) = {
            let mut current = self.settings_file();
            let mut next = current.clone();
            edit(&mut next)?;
            let before = std::mem::replace(&mut *current, next.clone());
            (before, next)
        };
        let saved = if after == before {
            Ok(())
        } else {
            self.store.save_settings(&after).await
        };
        Ok(SettingsEdit {
            before,
            after,
            saved,
        })
    }
}

/// Re-checks the session after every channel change or rate sample (active ids, paused/active, helper `update`).
pub(crate) async fn run_watcher(engine: Arc<Engine>) {
    loop {
        engine.session.changed.notified().await;
        engine.session_sync().await;
    }
}
