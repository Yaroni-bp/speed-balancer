//! Replacing the download session (ARCHITECTURE §18.9 "Session restart"): the SOCKS server, its
//! password and the monitor stay, so seeding goes on and no record changes state.

use std::sync::Arc;
use std::time::Duration;

use super::incoming::Link;
use super::session::Started;
use crate::engine::Engine;
use crate::error::EngineError;

/// Before the second try: the old session's DHT port may still be closing.
const START_RETRY: Duration = Duration::from_secs(1);

impl Engine {
    pub(super) async fn session_link(&self) -> Link {
        let running = self.torrent.running.lock().await;
        let Some(running) = running.as_ref() else {
            return Link::NotStarted;
        };
        running.session.as_ref().map_or(Link::Down, |s| Link::Up {
            incoming: running.incoming,
            listen: s.listen_addr(),
        })
    }

    /// Stops the session, then starts one for `incoming`; the two never overlap (same folder and
    /// `dht.json`). An error leaves no session; the next use or the owner task starts one.
    pub(super) async fn restart_torrent_session(
        self: &Arc<Self>,
        incoming: Option<u16>,
    ) -> Result<(), EngineError> {
        let _swap = self.torrent.swap.write().await;
        let mut slot = self.torrent.running.lock().await;
        let Some(running) = slot.as_mut() else {
            return Ok(());
        };
        if running.session.is_some() && running.incoming == incoming {
            return Ok(());
        }
        self.torrent.session_gen.send_modify(|n| *n += 1);
        self.torrents_idle();
        running.incoming = None;
        if let Some(old) = running.session.take() {
            old.stop().await;
        }
        let proxy_url = running.socks.proxy_url();
        let started = match incoming {
            Some(port) => self.start_listening_or_outgoing(&proxy_url, port).await?,
            None => self.start_twice(&proxy_url, None).await?,
        };
        self.reconcile_torrents(&started.session).await;
        running.adopt(started);
        tracing::info!("torrent session restarted");
        Ok(())
    }

    /// First session on this SOCKS server, or the next one after a restart left none.
    pub(super) async fn start_missing_session(
        &self,
        proxy_url: &str,
    ) -> Result<Started, EngineError> {
        match self.incoming_start_port() {
            Some(port) => self.start_listening_or_outgoing(proxy_url, port).await,
            None => self.start_session(proxy_url, None).await,
        }
    }

    /// Downloads matter more than incoming peers: when the listening session cannot start, the
    /// port closes and an outgoing-only session takes over.
    async fn start_listening_or_outgoing(
        &self,
        proxy_url: &str,
        port: u16,
    ) -> Result<Started, EngineError> {
        let round = self.torrent.incoming.round();
        if let Ok(started) = self.start_twice(proxy_url, Some(port)).await {
            return Ok(started);
        }
        tracing::warn!("torrent session with incoming peers failed, outgoing only");
        self.torrent.incoming.mark_failed(round);
        self.close_incoming().await;
        self.start_twice(proxy_url, None).await
    }

    async fn start_twice(
        &self,
        proxy_url: &str,
        incoming: Option<u16>,
    ) -> Result<Started, EngineError> {
        if let Ok(started) = self.start_session(proxy_url, incoming).await {
            return Ok(started);
        }
        tokio::time::sleep(START_RETRY).await;
        self.start_session(proxy_url, incoming).await
    }
}
