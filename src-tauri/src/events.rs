//! Engine events → `app.emit` under the contract names; also drives tray labels and toasts.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sb_core::api::{DownloadId, DownloadState, DownloadSummary, Incoming, Language, events};
use sb_engine::platform::{EngineEvent, EventSink};
use tauri::{AppHandle, Emitter, Manager};

use crate::notify;
use crate::tray::{self, Tray};

pub struct TauriSink {
    app: AppHandle,
    lang: Mutex<Language>,
    /// Last state sent per download: a toast fires only on the change into completed/error.
    states: Mutex<HashMap<DownloadId, DownloadState>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TauriSink {
    pub fn new(app: AppHandle, lang: Language) -> Self {
        Self {
            app,
            lang: Mutex::new(lang),
            states: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_language(&self, lang: Language) {
        *lock(&self.lang) = lang;
        if let Some(tray) = self.app.try_state::<Tray>() {
            tray.set_language(lang);
        }
    }

    fn on_download(&self, item: &DownloadSummary) {
        let before = lock(&self.states).insert(item.id.clone(), item.state);
        let finished = matches!(item.state, DownloadState::Completed | DownloadState::Error);
        if finished && before.is_some_and(|s| s != item.state) {
            let lang = *lock(&self.lang);
            notify::download_finished(&self.app, lang, item);
        }
    }

    fn side_effects(&self, event: &EngineEvent) {
        match event {
            EngineEvent::DownloadChanged(item) => self.on_download(item),
            EngineEvent::DownloadRemoved(removed) => {
                lock(&self.states).remove(&removed.id);
            }
            EngineEvent::SettingsChanged(settings) => self.set_language(settings.language),
            EngineEvent::ScheduleChanged(change) => {
                if let Some(toast) = change.toast {
                    notify::schedule_moved(&self.app, *lock(&self.lang), toast);
                }
            }
            EngineEvent::Handoff(_) => tray::show_main(&self.app),
            EngineEvent::CapWarning(toast) => {
                notify::cap_warning(&self.app, *lock(&self.lang), toast);
            }
            EngineEvent::SessionChanged(session) => {
                if let Some(tray) = self.app.try_state::<Tray>() {
                    tray.set_session(tray::is_on(session.state));
                }
            }
            _ => {}
        }
    }
}

impl EventSink for TauriSink {
    fn emit(&self, event: EngineEvent) {
        self.side_effects(&event);
        if matches!(event, EngineEvent::CapWarning(_)) {
            return;
        }
        if let Err(e) = self.app.emit(event.name(), &event) {
            tracing::warn!(event = event.name(), error = %e, "emit failed");
        }
    }
}

/// `app:incoming`: only pre-fills the add dialog; nothing starts without the user's click.
pub fn emit_incoming(app: &AppHandle, items: Vec<Incoming>) {
    for item in items {
        if let Err(e) = app.emit(events::APP_INCOMING, item) {
            tracing::warn!(error = %e, "emit app:incoming failed");
        }
    }
}
