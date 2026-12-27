//! Incoming torrent peers (FR-078, ARCHITECTURE §18.9): the owner task keeps the front and the
//! librqbit listener in line with the setting, the channels and the System-wide mode.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use librqbit::dht::Id20;
use sb_core::api::{ChannelId, DownloadState, TorrentIncoming, TorrentIncomingState};
use sb_core::peers::{InfoHash, Purpose, eligible};
use tokio::sync::Notify;

use crate::engine::Engine;
use crate::error::EngineError;
use crate::ids;
use crate::net::lock;
use crate::platform::EngineEvent;
use crate::ratelimit::RateGates;
use crate::socks::{Front, FrontConfig, FrontPolicy, FrontTiming};
use crate::store::SettingsFile;

/// Repeats failed binds and catches changes that emit no event.
const TICK: Duration = Duration::from_secs(5);
/// A download session that could not be started at all is tried again this often.
const SESSION_RETRY: Duration = Duration::from_secs(30);
const PORT_TRIES: usize = 10;
const PORT_RANDOM_BYTES: usize = 4;

struct OpenFront {
    port: u16,
    front: Arc<Front>,
    /// `close()` has begun; the entry stays until the port is free, so every closer waits for that.
    closing: bool,
}

#[derive(Default)]
struct Slot {
    open: Option<OpenFront>,
    /// Engine shutdown: nothing opens any more.
    stopped: bool,
    /// Bumped by every switch-off; a failure counts only for the round it happened in.
    round: u64,
    failed_round: Option<u64>,
}

/// Held by `TorrentState`. Lock order: `slot`, then settings or session core; `status` is a leaf.
#[derive(Default)]
pub(crate) struct IncomingState {
    /// The owner task is its only consumer.
    wake: Notify,
    slot: Mutex<Slot>,
    /// What the UI was told last; written by the owner task only.
    status: Mutex<TorrentIncoming>,
    /// Tests: starts of a listening session fail while this is set.
    #[cfg(any(test, feature = "testkit"))]
    pub(super) fail_starts: std::sync::atomic::AtomicBool,
}

impl IncomingState {
    /// Called for every outgoing engine event.
    pub(crate) fn observe(&self, event: &EngineEvent) {
        if matches!(
            event,
            EngineEvent::SettingsChanged(_)
                | EngineEvent::ChannelsChanged(_)
                | EngineEvent::SessionChanged(_)
        ) {
            self.wake();
        }
    }

    pub(super) fn wake(&self) {
        self.wake.notify_one();
    }

    pub(crate) fn port_busy(&self) -> bool {
        lock(&self.status).state == TorrentIncomingState::PortBusy
    }

    /// Dropping the front ends its listeners and tunnels.
    pub(super) fn stop(&self) {
        let mut slot = lock(&self.slot);
        slot.stopped = true;
        slot.open = None;
    }

    fn stopped(&self) -> bool {
        lock(&self.slot).stopped
    }

    pub(super) fn round(&self) -> u64 {
        lock(&self.slot).round
    }

    /// `round`: read before the start that failed, so an off and on meanwhile still tries again.
    pub(super) fn mark_failed(&self, round: u64) {
        lock(&self.slot).failed_round = Some(round);
    }

    fn failed(&self) -> bool {
        let slot = lock(&self.slot);
        slot.failed_round == Some(slot.round)
    }

    /// Returns when the port is free, also when another caller began the close.
    async fn close_front(&self) {
        let closing = lock(&self.slot).open.as_mut().map(|open| {
            open.closing = true;
            open.front.clone()
        });
        let Some(front) = closing else {
            return;
        };
        front.close().await;
        let mut slot = lock(&self.slot);
        if slot
            .open
            .as_ref()
            .is_some_and(|o| Arc::ptr_eq(&o.front, &front))
        {
            slot.open = None;
        }
    }

    /// Closes a front that is on its way out or on another port than the saved one.
    async fn close_stale_front(&self, port: Option<u16>) {
        let stale = lock(&self.slot)
            .open
            .as_ref()
            .is_some_and(|o| o.closing || Some(o.port) != port);
        if stale {
            self.close_front().await;
        }
    }

    fn accept_into(&self, session: SocketAddr) {
        if let Some(open) = lock(&self.slot).open.as_ref() {
            open.front.start(session);
        }
    }
}

/// The download session as the owner task sees it.
#[derive(Clone, Copy)]
pub(super) enum Link {
    NotStarted,
    /// A restart failed; only the SOCKS server runs.
    Down,
    Up {
        incoming: Option<u16>,
        listen: Option<SocketAddr>,
    },
}

enum Opening {
    /// Off, System-wide, shutting down or still closing: look again.
    Blocked,
    NoChannel,
    Busy,
    Open {
        port: u16,
        every_channel: bool,
    },
}

enum Step {
    Settled,
    Again,
}

/// The answers of the front; an engine that is going away accepts nothing.
struct IncomingPolicy {
    engine: Weak<Engine>,
}

impl FrontPolicy for IncomingPolicy {
    fn wants(&self, info_hash: &InfoHash) -> bool {
        let wanted = Id20::new(*info_hash).as_string();
        let engine = self.engine.upgrade();
        engine.is_some_and(|e| {
            e.torrent.items().values().any(|i| {
                let torrent = i.record.torrent.as_ref();
                i.record.state == DownloadState::Downloading
                    && torrent.is_some_and(|t| t.info_hash == wanted)
            })
        })
    }

    fn accepts(&self, channel: &ChannelId) -> bool {
        let engine = self.engine.upgrade();
        engine.is_some_and(|e| {
            e.eligible_channels()
                .iter()
                .any(|c| &c.id == channel && eligible(c, Purpose::Download))
        })
    }

    fn gates(&self) -> Option<RateGates> {
        self.engine.upgrade().map(|engine| engine.rate_gates())
    }
}

fn random_port() -> Result<u16, EngineError> {
    let invalid = |_| EngineError::Internal("random port");
    let hex = ids::random_hex(PORT_RANDOM_BYTES)?;
    let random = u32::from_str_radix(&hex, 16).map_err(invalid)?;
    let (first, last) = SettingsFile::TORRENT_PORTS.into_inner();
    let offset = random % (u32::from(last - first) + 1);
    u16::try_from(u32::from(first) + offset)
        .map_err(|_| EngineError::Internal("random port out of range"))
}

/// The owner task: one step per change or tick, repeated until nothing is left to do.
pub(crate) async fn run_incoming(engine: Arc<Engine>) {
    let incoming = &engine.torrent.incoming;
    let mut down_since = None;
    while !incoming.stopped() {
        if let Step::Again = engine.incoming_step(&mut down_since).await {
            continue;
        }
        tokio::select! {
            () = incoming.wake.notified() => {}
            () = tokio::time::sleep(TICK) => {}
        }
    }
}

impl Engine {
    /// Current state for `app_bootstrap`; later ones come in `torrentIncoming:changed`.
    pub fn torrent_incoming(&self) -> TorrentIncoming {
        *lock(&self.torrent.incoming.status)
    }

    /// Ends every listener and incoming tunnel and returns when the port is free. The owner task
    /// opens it again only if the setting and the session allow it.
    pub(crate) async fn close_incoming(&self) {
        self.torrent.incoming.close_front().await;
        self.torrent.incoming.wake();
    }

    /// The setting was saved as off: a later "on" starts afresh, also after a failure.
    pub(crate) async fn incoming_switched_off(&self) {
        lock(&self.torrent.incoming.slot).round += 1;
        self.close_incoming().await;
    }

    /// Port the next session start listens for; `None` = outgoing-only.
    pub(super) fn incoming_start_port(&self) -> Option<u16> {
        if self.torrent.incoming.failed() {
            return None;
        }
        let file = self.settings_file();
        file.torrent_port.filter(|_| file.settings.torrent_incoming)
    }

    /// Why nothing may listen now, whatever the channels are.
    fn incoming_blocked(&self) -> Option<TorrentIncomingState> {
        if !self.settings_file().settings.torrent_incoming {
            return Some(TorrentIncomingState::Off);
        }
        self.session
            .blocks_incoming()
            .then_some(TorrentIncomingState::SystemWide)
    }

    async fn incoming_step(self: &Arc<Self>, down_since: &mut Option<Instant>) -> Step {
        let incoming = &self.torrent.incoming;
        let blocked = self.incoming_blocked();
        let failed = incoming.failed().then_some(TorrentIncomingState::Failed);
        if let Some(state) = blocked.or(failed) {
            incoming.close_front().await;
            self.publish_incoming(state);
            let keep_listening = state == TorrentIncomingState::SystemWide;
            self.settle_session(keep_listening, down_since).await;
            return Step::Settled;
        }
        if let Link::NotStarted = self.session_link().await {
            incoming.close_front().await;
            self.publish_incoming(TorrentIncomingState::Waiting);
            return Step::Settled;
        }
        let state = match self.open_front().await {
            Opening::Blocked => return Step::Again,
            Opening::NoChannel => TorrentIncomingState::Waiting,
            Opening::Busy => TorrentIncomingState::PortBusy,
            Opening::Open { port, .. } => return self.connect_front(port, down_since).await,
        };
        self.publish_incoming(state);
        self.settle_session(true, down_since).await;
        Step::Settled
    }

    /// The port is open: peers go to the session started for it, or that session is started first.
    async fn connect_front(self: &Arc<Self>, port: u16, down_since: &mut Option<Instant>) -> Step {
        match self.session_link().await {
            Link::Up {
                incoming: Some(started_for),
                listen: Some(session),
            } if started_for == port => {
                self.torrent.incoming.accept_into(session);
                self.publish_incoming(TorrentIncomingState::Listening);
                Step::Settled
            }
            Link::NotStarted => Step::Again,
            _ => {
                self.replace_session(Some(port), down_since).await;
                Step::Again
            }
        }
    }

    /// Nothing accepts now: a listening session is replaced by an outgoing-only one unless
    /// `keep_listening`; a session that is down is started again every `SESSION_RETRY`.
    async fn settle_session(
        self: &Arc<Self>,
        keep_listening: bool,
        down_since: &mut Option<Instant>,
    ) {
        let replace = match self.session_link().await {
            Link::NotStarted => false,
            Link::Up { incoming, .. } => incoming.is_some() && !keep_listening,
            Link::Down => down_since.is_none_or(|at| at.elapsed() >= SESSION_RETRY),
        };
        if replace {
            self.replace_session(None, down_since).await;
        }
    }

    async fn replace_session(
        self: &Arc<Self>,
        incoming: Option<u16>,
        down_since: &mut Option<Instant>,
    ) {
        *down_since = match self.restart_torrent_session(incoming).await {
            Ok(()) => None,
            Err(e) => {
                tracing::warn!(error = %e, "torrent session restart failed");
                Some(Instant::now())
            }
        };
    }

    fn incoming_channels(&self) -> Vec<(ChannelId, Ipv4Addr)> {
        self.eligible_channels()
            .into_iter()
            .filter(|c| eligible(c, Purpose::Download))
            .filter_map(|c| Some((c.id, c.ipv4?.parse().ok()?)))
            .collect()
    }

    /// Listeners on the usable channels: on the saved port, else on a new one free on all of them.
    async fn open_front(self: &Arc<Self>) -> Opening {
        let saved = self.settings_file().torrent_port;
        self.torrent.incoming.close_stale_front(saved).await;
        match saved {
            Some(port) => self.listen_on(port),
            None => self.pick_port().await,
        }
    }

    async fn pick_port(self: &Arc<Self>) -> Opening {
        for _ in 0..PORT_TRIES {
            let Ok(port) = random_port() else {
                break;
            };
            let opening = self.listen_on(port);
            match opening {
                Opening::Open {
                    every_channel: true,
                    ..
                } => {
                    self.save_torrent_port(port).await;
                    return opening;
                }
                Opening::Open { .. } | Opening::Busy => self.torrent.incoming.close_front().await,
                Opening::Blocked | Opening::NoChannel => return opening,
            }
        }
        Opening::Busy
    }

    async fn save_torrent_port(&self, port: u16) {
        let written = self.write_settings(|file| {
            file.torrent_port = Some(port);
            Ok(())
        });
        if !matches!(written.await, Ok(edit) if edit.saved.is_ok()) {
            tracing::warn!("saving the port for incoming peers failed");
        }
    }

    /// Checked and opened under one lock, so a close that comes later finds the front (S6-8).
    fn listen_on(self: &Arc<Self>, port: u16) -> Opening {
        let channels = self.incoming_channels();
        let mut slot = lock(&self.torrent.incoming.slot);
        if slot.stopped || self.incoming_blocked().is_some() {
            return Opening::Blocked;
        }
        if channels.is_empty() {
            if let Some(open) = slot.open.as_ref() {
                open.front.listen(&[]);
            }
            return Opening::NoChannel;
        }
        let open = slot.open.get_or_insert_with(|| OpenFront {
            port,
            front: Arc::new(self.new_front(port)),
            closing: false,
        });
        if open.closing || open.port != port {
            return Opening::Blocked;
        }
        match open.front.listen(&channels) {
            0 => Opening::Busy,
            listening => Opening::Open {
                port,
                every_channel: listening == channels.len(),
            },
        }
    }

    fn new_front(self: &Arc<Self>, port: u16) -> Front {
        let config = FrontConfig {
            platform: self.platform.net.clone(),
            policy: Arc::new(IncomingPolicy {
                engine: Arc::downgrade(self),
            }),
            tunnels: self.socks.tunnels.clone(),
            timing: FrontTiming::default(),
        };
        Front::new(config, port)
    }

    /// `torrentIncoming:changed` when the state or the port differs from the last one told.
    fn publish_incoming(&self, state: TorrentIncomingState) {
        let port = self.settings_file().torrent_port;
        let status = TorrentIncoming { state, port };
        let before = std::mem::replace(&mut *lock(&self.torrent.incoming.status), status);
        if before != status {
            tracing::info!(?state, "incoming peers");
            self.emit(EngineEvent::TorrentIncomingChanged(status));
        }
    }
}

#[cfg(any(test, feature = "testkit"))]
impl Engine {
    /// Test hook: every start of a listening session fails while `on`.
    pub fn testkit_fail_incoming_start(&self, on: bool) {
        let flag = &self.torrent.incoming.fail_starts;
        flag.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// The seeding session's SOCKS address and password; both must outlive a session restart.
    pub async fn testkit_seed_proxy_url(&self) -> Option<String> {
        let running = self.torrent.running.lock().await;
        running.as_ref().map(|r| r.seed_proxy_url())
    }

    /// librqbit's own loopback listener, `None` when it has none.
    pub async fn testkit_torrent_listen_addr(&self) -> Option<SocketAddr> {
        match self.session_link().await {
            Link::Up { listen, .. } => listen,
            _ => None,
        }
    }
}
