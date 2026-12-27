//! In-process SOCKS5 server for torrent peers (contracts/socks5-internal.md): loopback only,
//! RFC 1929 auth, CONNECT only, each tunnel dialed out of one channel and counted to it.
//! `front` is the other direction: incoming torrent peers, relayed with the same accounting.

mod accounting;
mod front;
mod server;
mod tunnel;

use std::sync::Arc;

pub use accounting::{ChannelTally, TunnelGuard, Tunnels};
#[cfg(any(test, feature = "testkit"))]
pub use front::FrontLoad;
pub use front::{
    Front, FrontConfig, FrontPolicy, FrontTiming, IDLE_TUNNEL, LOCAL_CLOSED_LINGER,
    LOCAL_CONNECT_TIMEOUT, MAX_HANDSHAKES, MAX_INCOMING, MAX_PER_IP, PEER_HANDSHAKE_TIMEOUT,
    WRITE_STALL,
};
pub use server::{
    HANDSHAKE_TIMEOUT, MAX_TUNNELS, SEED_USERNAME, SocksConfig, SocksServer, TunnelPolicy, USERNAME,
};
pub use tunnel::TunnelCuts;

/// SOCKS state held by `Engine`: the counters outlive server restarts.
#[derive(Debug, Default)]
pub(crate) struct SocksState {
    pub(crate) tunnels: Arc<Tunnels>,
}
