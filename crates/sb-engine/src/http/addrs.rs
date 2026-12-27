//! The server addresses a run may spread its connections over (FR-075), resolved once per run.

use std::net::SocketAddr;
use std::time::Duration;

use url::Url;

use crate::net::ChannelClient;

/// A slow resolver only costs the spreading, never the download.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
/// Addresses kept per source, in resolver order.
const MAX_ADDRS: usize = 8;
/// With fewer there is nothing to spread over.
const MIN_ADDRS: usize = 2;

/// Distinct allowed addresses of the URL's host; empty = connect as without spreading. An IP-literal
/// host has a single address, so it is never spread.
pub(crate) async fn spread_addrs(client: &ChannelClient, url: &Url) -> Vec<SocketAddr> {
    let resolved = tokio::time::timeout(RESOLVE_TIMEOUT, client.resolve_safe(url)).await;
    let Ok(Ok(found)) = resolved else {
        return Vec::new();
    };
    let mut addrs = Vec::new();
    for addr in found {
        if !addrs.contains(&addr) {
            addrs.push(addr);
        }
    }
    addrs.truncate(MAX_ADDRS);
    if addrs.len() < MIN_ADDRS {
        addrs.clear();
    }
    addrs
}
