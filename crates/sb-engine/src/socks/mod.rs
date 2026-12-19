//! In-process SOCKS5 server for torrent peers (contracts/socks5-internal.md): loopback only,
//! RFC 1929 auth, CONNECT only, each tunnel dialed out of one channel and counted to it.

mod accounting;
mod server;
mod tunnel;

use std::sync::Arc;

pub use accounting::{ChannelTally, TunnelGuard, Tunnels};
pub use server::{
    HANDSHAKE_TIMEOUT, MAX_TUNNELS, SEED_USERNAME, SocksConfig, SocksServer, TunnelPolicy, USERNAME,
};

/// SOCKS state held by `Engine`: the counters outlive server restarts.
#[derive(Debug, Default)]
pub(crate) struct SocksState {
    pub(crate) tunnels: Arc<Tunnels>,
}
