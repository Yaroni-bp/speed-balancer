//! The librqbit session: every peer and HTTP-tracker connection through the in-process SOCKS5
//! server (`proxy_url`), no UPnP, no LSD, state under `<data_dir>/torrents/`. It listens on loopback
//! only while incoming peers are on (FR-078), otherwise not at all.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::str::FromStr;
use std::sync::{Arc, Weak};

use librqbit::api::TorrentIdOrHash;
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::{
    ConnectionOptions, DhtSessionConfig, ListenerMode, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, SessionPersistenceConfig,
};
use sb_core::api::{AppError, Channel, ChannelId, DownloadKind, DownloadState};
use sb_core::peers::{PickCtx, Purpose, eligible, pick_channel};
use std::sync::atomic::Ordering;
use tokio::task::JoinHandle;

use super::{Item, LiveView, status};
use crate::engine::{Engine, now_ms};
use crate::error::EngineError;
use crate::ratelimit::RateGates;
use crate::socks::{SocksConfig, SocksServer, TunnelPolicy};

pub(super) const TORRENTS_DIR: &str = "torrents";
const DHT_FILE: &str = "dht.json";

/// The SOCKS server and status task with their session; the first two outlive a session restart.
pub(crate) struct Running {
    pub(super) socks: SocksServer,
    monitor: JoinHandle<()>,
    /// The port `session` was started with for incoming peers.
    pub(super) incoming: Option<u16>,
    /// `None` only during a restart and after one that failed.
    pub(super) session: Option<Arc<Session>>,
}

/// A session and the incoming port it was started with.
pub(super) struct Started {
    pub(super) session: Arc<Session>,
    pub(super) incoming: Option<u16>,
}

impl Running {
    pub(super) fn adopt(&mut self, started: Started) -> Arc<Session> {
        self.incoming = started.incoming;
        self.session = Some(started.session.clone());
        started.session
    }

    /// The same SOCKS server serves the seeding session under its own username.
    pub(super) fn seed_proxy_url(&self) -> String {
        self.socks.seed_proxy_url()
    }

    pub(super) fn recheck_seed_tunnels(&self) {
        self.socks.recheck_seed();
    }

    /// Saved item states stay authoritative: the next launch re-applies them (see `reconcile`).
    pub(super) fn stop(self) {
        self.monitor.abort();
        drop(self.socks);
        drop(self.session);
    }
}

/// librqbit's own listener for peers the front has checked (S6-9): loopback, TCP, a free port;
/// peers elsewhere are told `port`, the front's.
fn local_listener(port: u16) -> ListenerOptions {
    ListenerOptions {
        mode: ListenerMode::TcpOnly,
        listen_addr: (Ipv4Addr::LOCALHOST, 0).into(),
        enable_upnp_port_forwarding: false,
        announce_port: Some(port),
        ..ListenerOptions::default()
    }
}

/// librqbit options. DHT (direct UDP, needed for magnets) is on unless a test turns it off.
/// `incoming`: the port of the front; `None` = no listener.
pub fn session_options(
    proxy_url: String,
    dir: &Path,
    dht: bool,
    incoming: Option<u16>,
) -> SessionOptions {
    let dht = dht.then(|| DhtSessionConfig {
        bootstrap_addrs: None,
        port: None,
        persistence: Some(DhtPersistenceConfig {
            dump_interval: None,
            config_filename: Some(dir.join(DHT_FILE)),
        }),
    });
    SessionOptions {
        dht,
        fastresume: true,
        persistence: Some(SessionPersistenceConfig::Json {
            folder: Some(dir.to_owned()),
        }),
        listen: incoming.map(local_listener),
        connect: Some(ConnectionOptions {
            proxy_url: Some(proxy_url),
            ..ConnectionOptions::default()
        }),
        disable_local_service_discovery: true,
        ..SessionOptions::default()
    }
}

pub(super) fn info_hash_id(hex: &str) -> Option<Id20> {
    Id20::from_str(hex).ok()
}

pub(super) fn handle_for(session: &Session, info_hash: &str) -> Option<Arc<ManagedTorrent>> {
    session.get(TorrentIdOrHash::Hash(info_hash_id(info_hash)?))
}

/// Peer channel choice for the SOCKS server, from the live engine state.
struct EnginePolicy {
    engine: Weak<Engine>,
}

impl EnginePolicy {
    fn pick_for(&self, purpose: Purpose, open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        self.engine.upgrade()?.pick_peer_channel(purpose, open)
    }
}

impl Engine {
    /// New tunnels only on the latest eligible set (FR-055); open ones are never moved (FR-056).
    pub(crate) fn pick_peer_channel(
        &self,
        purpose: Purpose,
        open: &HashMap<ChannelId, u32>,
    ) -> Option<ChannelId> {
        let ctx = PickCtx { purpose };
        pick_channel(&self.eligible_channels(), open, &self.torrent.speeds(), ctx)
    }

    /// Test hook: the channel the SOCKS server would give a new tunnel now.
    #[cfg(any(test, feature = "testkit"))]
    pub fn testkit_pick_peer_channel(&self, seed: bool) -> Option<ChannelId> {
        let purpose = if seed {
            Purpose::Seed
        } else {
            Purpose::Download
        };
        self.pick_peer_channel(purpose, &HashMap::new())
    }
}

/// `peers::eligible` does not look at bind failures; such a channel cannot carry a tunnel.
fn usable_channels(engine: &Engine) -> Vec<Channel> {
    engine
        .channels()
        .into_iter()
        .filter(|c| !c.bind_failed)
        .collect()
}

impl TunnelPolicy for EnginePolicy {
    fn pick(&self, open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        self.pick_for(Purpose::Download, open)
    }

    fn pick_seed(&self, open: &HashMap<ChannelId, u32>) -> Option<ChannelId> {
        self.pick_for(Purpose::Seed, open)
    }

    /// Fails closed while the engine is going away. Role is not asked: an open tunnel on a backup
    /// is running work and stays when a main comes back (FR-056).
    fn keeps_seed(&self, channel: &ChannelId) -> bool {
        let Some(engine) = self.engine.upgrade() else {
            return false;
        };
        usable_channels(&engine)
            .iter()
            .any(|c| &c.id == channel && eligible(c, Purpose::Seed))
    }

    fn gates(&self) -> Option<RateGates> {
        self.engine.upgrade().map(|engine| engine.rate_gates())
    }

    /// Fails closed while the engine is going away.
    fn is_own_address(&self, ip: IpAddr) -> bool {
        let Some(engine) = self.engine.upgrade() else {
            return true;
        };
        engine
            .channels()
            .iter()
            .flat_map(|c| [c.ipv4.as_deref(), c.ipv6.as_deref()])
            .flatten()
            .any(|own| own.parse::<IpAddr>().is_ok_and(|own| own == ip))
    }
}

impl Engine {
    /// The running session; SOCKS server + librqbit start on first use.
    pub(super) async fn torrent_session(self: &Arc<Self>) -> Result<Arc<Session>, AppError> {
        self.torrent_items_loaded().await;
        let mut slot = self.torrent.running.lock().await;
        if let Some(session) = slot.as_ref().and_then(|r| r.session.clone()) {
            return Ok(session);
        }
        let session = match slot.as_mut() {
            Some(running) => {
                let proxy_url = running.socks.proxy_url();
                let started = self.start_missing_session(&proxy_url).await?;
                self.reconcile_torrents(&started.session).await;
                running.adopt(started)
            }
            None => {
                let socks = self.start_socks().await?;
                let started = self.start_missing_session(&socks.proxy_url()).await?;
                let running = Running {
                    socks,
                    monitor: tokio::spawn(status::run_monitor(self.clone())),
                    incoming: None,
                    session: None,
                };
                slot.insert(running).adopt(started)
            }
        };
        self.torrent.incoming.wake();
        Ok(session)
    }

    /// Tests switch DHT off before the first torrent action so no packet leaves the container.
    #[cfg(any(test, feature = "testkit"))]
    pub fn set_torrent_dht(&self, on: bool) {
        self.torrent.dht.store(on, Ordering::Relaxed);
    }

    /// The session only if it is already running (status ticks never start it).
    pub(super) async fn torrent_session_if_running(&self) -> Option<Arc<Session>> {
        let running = self.torrent.running.lock().await;
        running.as_ref().and_then(|r| r.session.clone())
    }

    async fn start_socks(self: &Arc<Self>) -> Result<SocksServer, EngineError> {
        let config = SocksConfig {
            dialer: self.dialer.clone(),
            policy: Arc::new(EnginePolicy {
                engine: Arc::downgrade(self),
            }),
            tunnels: self.socks.tunnels.clone(),
        };
        SocksServer::start(config).await
    }

    /// One try, for incoming peers on the front's port `incoming` or outgoing-only.
    pub(super) async fn start_session(
        &self,
        proxy_url: &str,
        incoming: Option<u16>,
    ) -> Result<Started, EngineError> {
        #[cfg(any(test, feature = "testkit"))]
        if incoming.is_some() && self.torrent.incoming.fail_starts.load(Ordering::Relaxed) {
            return Err(EngineError::Internal("start failed by a test"));
        }
        let dir = self.store.dir().join(TORRENTS_DIR);
        let dht = self.torrent.dht.load(Ordering::Relaxed);
        let opts = session_options(proxy_url.to_owned(), &dir, dht, incoming);
        // The error text can contain the proxy URL with its password: never log or forward it.
        let session = Session::new_with_opts(dir, opts)
            .await
            .map_err(|_| EngineError::Internal("torrent session start failed"))?;
        Ok(Started { session, incoming })
    }

    /// Loads torrent items from the store once.
    pub(super) async fn torrent_items_loaded(&self) {
        self.torrent
            .loaded
            .get_or_init(|| async {
                let records = self.store.load_downloads().await;
                let lists = self.settings().categories;
                let mut items = self.torrent.items();
                let torrents = records
                    .into_iter()
                    .filter(|r| r.kind == DownloadKind::Torrent && r.torrent.is_some());
                for mut record in torrents {
                    // Bulk remove keeps files of items with `completed_at`; old records may lack it.
                    if super::release::is_finished(record.state) {
                        record.completed_at.get_or_insert_with(now_ms);
                    }
                    record.derive_category(&lists);
                    let live = LiveView::default();
                    items.insert(record.id.clone(), Item { record, live });
                }
            })
            .await;
    }

    /// Re-applies each saved state to librqbit (its own pause flags may differ after a quit).
    pub(super) async fn reconcile_torrents(&self, session: &Arc<Session>) {
        let wanted: Vec<(String, bool)> = self
            .torrent
            .items()
            .values()
            .filter_map(|item| {
                let hash = item.record.torrent.as_ref()?.info_hash.clone();
                let run = matches!(
                    item.record.state,
                    DownloadState::Downloading | DownloadState::Seeding
                );
                Some((hash, run))
            })
            .collect();
        for (hash, run) in wanted {
            let Some(handle) = handle_for(session, &hash) else {
                continue;
            };
            let result = match (run, handle.is_paused()) {
                (true, true) => session.unpause(&handle).await,
                (false, false) => session.pause(&handle).await,
                _ => Ok(()),
            };
            if result.is_err() {
                tracing::warn!(info_hash = %hash, "torrent state not re-applied");
            }
        }
    }
}

/// At launch: the session starts only when torrent items exist; finished ones are released,
/// the others' saved states resume.
pub(crate) async fn resume_at_launch(engine: Arc<Engine>) {
    engine.torrent_items_loaded().await;
    if engine.torrent.items().is_empty() {
        return;
    }
    let _swap = engine.torrent.swap.read().await;
    match engine.torrent_session().await {
        Ok(session) => {
            engine.release_finished_at_launch(&session).await;
            engine.reconcile_torrents(&session).await;
        }
        Err(e) => tracing::warn!(code = ?e.code, "torrent session start failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn librqbit_uses_the_proxy_and_never_listens() {
        let url = "socks5://sb:00112233445566778899aabbccddeeff@127.0.0.1:40000".to_owned();
        let dir = Path::new("/data/torrents");
        let opts = session_options(url.clone(), dir, true, None);
        let connect = opts.connect.as_ref().unwrap();
        assert_eq!(connect.proxy_url.as_deref(), Some(url.as_str()));
        assert!(opts.listen.is_none(), "no listen port, so no UPnP");
        assert!(opts.disable_local_service_discovery);
        let dht = opts.dht.as_ref().unwrap();
        let dht_file = dht.persistence.as_ref().unwrap().config_filename.clone();
        assert_eq!(dht_file, Some(dir.join(DHT_FILE)));
        assert!(session_options(url.clone(), dir, false, None).dht.is_none());

        let listen = session_options(url, dir, false, Some(20_001))
            .listen
            .unwrap();
        assert!(matches!(listen.mode, ListenerMode::TcpOnly));
        assert_eq!(listen.listen_addr, (Ipv4Addr::LOCALHOST, 0).into());
        assert_eq!(listen.announce_port, Some(20_001));
        assert!(!listen.enable_upnp_port_forwarding);
    }
}
