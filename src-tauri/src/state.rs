//! Managed state shared by commands, tray and quit.

use std::sync::{Arc, Mutex, PoisonError};

use sb_core::api::{AppNotice, Incoming};
use sb_engine::Engine;

pub struct AppState {
    pub engine: Arc<Engine>,
    /// Leftover-check notices from launch (ARCHITECTURE §5).
    launch_notices: Vec<AppNotice>,
    /// First launch's command-line items; handed to the UI once.
    incoming: Mutex<Vec<Incoming>>,
}

impl AppState {
    pub fn new(
        engine: Arc<Engine>,
        launch_notices: Vec<AppNotice>,
        incoming: Vec<Incoming>,
    ) -> Self {
        Self {
            engine,
            launch_notices,
            incoming: Mutex::new(incoming),
        }
    }

    /// Launch notices still valid now: the restore banner goes once the user has restored.
    pub fn notices(&self) -> Vec<AppNotice> {
        let restore_needed = self.engine.restore_needed();
        self.launch_notices
            .iter()
            .copied()
            .filter(|n| *n != AppNotice::NetworkRestoreNeeded || restore_needed)
            .collect()
    }

    /// The first bootstrap gets the items; a reloaded page must not pre-fill the dialog again.
    pub fn take_incoming(&self) -> Vec<Incoming> {
        std::mem::take(&mut *self.incoming.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
