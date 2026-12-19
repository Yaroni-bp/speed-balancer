//! Per-channel link state shared by the fake platform and the test server.
//! A fake channel is a loopback source address (127.0.0.N); the server tells channels apart by peer IP.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use crate::net::lock;
use crate::platform::Counters;

#[derive(Debug, Clone)]
struct Link {
    /// Adapter present (kill switch).
    up: bool,
    /// Upstream reachable; false = adapter up but no internet.
    internet: bool,
    public_ip: IpAddr,
    counters: Counters,
    trace_hits: Vec<Instant>,
}

#[derive(Debug, Default)]
pub struct Ledger {
    links: Mutex<HashMap<IpAddr, Link>>,
}

impl Ledger {
    fn links(&self) -> MutexGuard<'_, HashMap<IpAddr, Link>> {
        lock(&self.links)
    }

    fn with<R>(&self, src: IpAddr, f: impl FnOnce(&mut Link) -> R) -> Option<R> {
        self.links().get_mut(&src).map(f)
    }

    pub fn register(&self, src: IpAddr, public_ip: IpAddr) {
        let link = Link {
            up: true,
            internet: true,
            public_ip,
            counters: Counters::default(),
            trace_hits: Vec::new(),
        };
        self.links().insert(src, link);
    }

    pub fn set_up(&self, src: IpAddr, up: bool) {
        self.with(src, |l| l.up = up);
    }

    pub fn set_internet(&self, src: IpAddr, internet: bool) {
        self.with(src, |l| l.internet = internet);
    }

    pub fn set_public_ip(&self, src: IpAddr, ip: IpAddr) {
        self.with(src, |l| l.public_ip = ip);
    }

    pub fn is_up(&self, src: IpAddr) -> bool {
        self.with(src, |l| l.up).unwrap_or(false)
    }

    /// The server serves this source (adapter up and internet reachable).
    pub fn alive(&self, src: IpAddr) -> bool {
        self.with(src, |l| l.up && l.internet).unwrap_or(false)
    }

    pub fn public_ip(&self, src: IpAddr) -> Option<IpAddr> {
        self.with(src, |l| l.public_ip)
    }

    pub fn add_rx(&self, src: IpAddr, bytes: u64) {
        self.with(src, |l| l.counters.rx_bytes += bytes);
    }

    pub fn add_tx(&self, src: IpAddr, bytes: u64) {
        self.with(src, |l| l.counters.tx_bytes += bytes);
    }

    pub fn counters(&self, src: IpAddr) -> Option<Counters> {
        self.with(src, |l| l.counters)
    }

    pub fn record_trace(&self, src: IpAddr) {
        self.with(src, |l| l.trace_hits.push(Instant::now()));
    }

    /// When the health endpoint was requested from this source (answered or not).
    pub fn trace_hits(&self, src: IpAddr) -> Vec<Instant> {
        self.with(src, |l| l.trace_hits.clone()).unwrap_or_default()
    }
}
