//! The seeding-only librqbit session (D16): no persistence, no fastresume, no DHT, LSD or listen
//! port; peers come from HTTP(S) trackers through the SOCKS server as user `seed`. Started on the
//! first seed, stopped 60 s after the last one leaves.

use std::sync::Arc;
use std::time::{Duration, Instant};

use librqbit::storage::{BoxStorageFactory, StorageFactoryExt};
use librqbit::{ConnectionOptions, Session, SessionOptions};
use sb_core::api::{AppError, DownloadState};

use super::super::session::TORRENTS_DIR;
use super::storage::SeedStorageFactory;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::net::lock;

/// The seeding session stays this long after its last torrent left.
const IDLE_STOP: Duration = Duration::from_secs(60);

/// librqbit options of the seeding session; `factory` is `SeedStorageFactory`.
pub fn seed_session_options(proxy_url: String, factory: BoxStorageFactory) -> SessionOptions {
    SessionOptions {
        dht: None,
        fastresume: false,
        persistence: None,
        listen: None,
        connect: Some(ConnectionOptions {
            proxy_url: Some(proxy_url),
            ..ConnectionOptions::default()
        }),
        disable_local_service_discovery: true,
        default_storage_factory: Some(factory),
        ..SessionOptions::default()
    }
}

fn seeding_state(state: DownloadState) -> bool {
    matches!(state, DownloadState::Seeding | DownloadState::Checking)
}

impl Engine {
    /// The running seeding session, started on first use. It shares the download session's SOCKS
    /// server, which runs whenever torrent items exist (`resume_at_launch`).
    pub(in crate::torrent) async fn seed_session(&self) -> Result<Arc<Session>, AppError> {
        let mut running = self.torrent.seed.running.lock().await;
        if let Some(session) = running.as_ref() {
            return Ok(session.clone());
        }
        let proxy_url = {
            let download = self.torrent.running.lock().await;
            download.as_ref().map(|r| r.seed_proxy_url())
        };
        let proxy_url = proxy_url.ok_or(EngineError::Internal("socks server not running"))?;
        let factory =
            SeedStorageFactory::new(self.torrent.seed.plans.clone(), self.platform.net.clone());
        let opts = seed_session_options(proxy_url, factory.boxed());
        let dir = self.store.dir().join(TORRENTS_DIR);
        // The error text can contain the proxy URL with its password: never log or forward it.
        let session = Session::new_with_opts(dir, opts)
            .await
            .map_err(|_| EngineError::Internal("seeding session start failed"))?;
        *lock(&self.torrent.seed.idle_since) = None;
        *running = Some(session.clone());
        Ok(session)
    }

    /// Never starts the session (status ticks).
    pub(in crate::torrent) async fn seed_session_if_running(&self) -> Option<Arc<Session>> {
        self.torrent.seed.running.lock().await.clone()
    }

    /// Test door: whether the seeding session has this torrent.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn torrent_in_seed_session(&self, info_hash: &str) -> bool {
        let session = self.seed_session_if_running().await;
        session.is_some_and(|s| super::super::session::handle_for(&s, info_hash).is_some())
    }

    /// Stops the seeding session once nothing has seeded or checked for `IDLE_STOP`.
    pub(super) async fn stop_idle_seed_session(&self) {
        let busy = self
            .torrent
            .items()
            .values()
            .any(|i| seeding_state(i.record.state));
        let idle_for = {
            let mut since = lock(&self.torrent.seed.idle_since);
            if busy {
                *since = None;
                return;
            }
            since.get_or_insert_with(Instant::now).elapsed()
        };
        if idle_for < IDLE_STOP {
            return;
        }
        let session = self.torrent.seed.running.lock().await.take();
        if let Some(session) = session {
            session.stop().await;
            tracing::info!("seeding session stopped");
        }
        *lock(&self.torrent.seed.idle_since) = None;
    }

    /// Open `seed` tunnels re-check their channel (gate tick).
    pub(super) async fn recheck_seed_tunnels(&self) {
        if let Some(running) = self.torrent.running.lock().await.as_ref() {
            running.recheck_seed_tunnels();
        }
    }
}
