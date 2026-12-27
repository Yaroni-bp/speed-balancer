//! Where the connections of a ranged run go (ARCHITECTURE §18.4). An endpoint is a source (the main
//! link or a mirror) plus one of its server addresses, or no address = dial like a plain request. A
//! stream leases an endpoint for its connections; a failing one goes off per channel, one with a wrong
//! file goes off everywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hyper::StatusCode;
use hyper::header::HeaderValue;
use sb_core::api::{ChannelId, MirrorSkipReason};
use sb_core::resume::Validators;
use url::Url;

use super::ctx::RequestCtx;
use super::probe::Probed;
use crate::error::EngineError;
use crate::net::lock;
use crate::store::ValidatorsRecord;

/// Strikes without written bytes in between that turn an endpoint off on a channel.
const MAX_STRIKES: u8 = 2;
/// Streams dropped together count as one strike, and the endpoint rests this long after it.
const STRIKE_REST: Duration = Duration::from_millis(500);
/// A stream moves only to an endpoint with at least this much less load, so streams don't swap places.
const MOVE_GAIN: usize = 2;

/// Main sorts first, then the mirrors as the user added them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SourceKind {
    Main,
    Mirror(usize),
}

/// One link the file is downloaded from.
pub(crate) struct Source {
    pub kind: SourceKind,
    pub url: Url,
    /// `If-Range` value (ETag, else Last-Modified), so a changed file never yields a 206.
    pub if_range: Option<HeaderValue>,
    pub validators: Validators,
    /// Browser headers for this run's requests; set from the run's probe chain, empty for a mirror.
    pub ctx: RequestCtx,
}

impl Source {
    /// The link as its probe found it; validators and headers are never another source's.
    pub(crate) fn new(kind: SourceKind, probed: &Probed) -> Self {
        Self {
            kind,
            url: probed.final_url.clone(),
            if_range: if_range(&probed.validators),
            validators: probed.validators.to_validators(probed.size),
            ctx: probed.ctx.clone(),
        }
    }
}

/// `If-Range` needs a strong ETag; otherwise Last-Modified.
fn if_range(validators: &ValidatorsRecord) -> Option<HeaderValue> {
    let strong = validators
        .etag
        .as_deref()
        .filter(|e| !e.trim().starts_with("W/"));
    strong
        .or(validators.last_modified.as_deref())
        .and_then(|v| HeaderValue::from_str(v).ok())
}

/// IP families a channel has an address of.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Families {
    pub ipv4: bool,
    pub ipv6: bool,
}

impl Families {
    fn has(self, addr: SocketAddr) -> bool {
        if addr.is_ipv4() { self.ipv4 } else { self.ipv6 }
    }
}

/// The key of health and wrong-file marks: a mirror may share an address with main.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Endpoint {
    kind: SourceKind,
    /// `None` is the plain dial.
    addr: Option<SocketAddr>,
}

/// The plain dial of main: an endpoint like others, and the fallback when no other one is usable.
const PLAIN_MAIN: Endpoint = Endpoint {
    kind: SourceKind::Main,
    addr: None,
};

/// A source in the pool and its endpoints: one per address, or its plain dial.
struct Site {
    source: Arc<Source>,
    endpoints: Vec<Endpoint>,
}

impl Site {
    fn new(source: Source, addrs: &[SocketAddr]) -> Self {
        let kind = source.kind;
        let at = |addr| Endpoint { kind, addr };
        let endpoints = if addrs.is_empty() {
            vec![at(None)]
        } else {
            addrs.iter().map(|addr| at(Some(*addr))).collect()
        };
        Self {
            source: Arc::new(source),
            endpoints,
        }
    }
}

/// One endpoint as one channel sees it.
#[derive(Debug, Clone, Copy, Default)]
struct Health {
    leases: usize,
    /// Connections replaced here as slow; they keep counting as load.
    replaced: usize,
    strikes: u8,
    struck_at: Option<Instant>,
    off: bool,
}

impl Health {
    fn load(&self) -> usize {
        self.leases + self.replaced
    }

    fn resting(&self) -> bool {
        self.struck_at.is_some_and(|t| t.elapsed() < STRIKE_REST)
    }

    fn strike(&mut self) {
        if self.resting() {
            return;
        }
        self.struck_at = Some(Instant::now());
        self.strikes += 1;
        self.off |= self.strikes >= MAX_STRIKES;
    }
}

/// How busy an endpoint or a whole source is for a channel; compared field by field, in this order.
#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Weight {
    load: usize,
    replaced: usize,
    leases_everywhere: usize,
}

#[derive(Default)]
struct State {
    /// Main first, then the mirrors that passed their check.
    sites: Vec<Site>,
    health: BTreeMap<ChannelId, BTreeMap<Endpoint, Health>>,
    /// Channels that carry the run now.
    channels: BTreeMap<ChannelId, Families>,
    /// Endpoints that served another file.
    wrong: BTreeSet<Endpoint>,
}

impl State {
    fn health(&self, channel: &ChannelId, endpoint: Endpoint) -> Health {
        let of_channel = self.health.get(channel);
        of_channel
            .and_then(|h| h.get(&endpoint))
            .copied()
            .unwrap_or_default()
    }

    fn health_mut(&mut self, channel: &ChannelId, endpoint: Endpoint) -> &mut Health {
        let of_channel = self.health.entry(channel.clone()).or_default();
        of_channel.entry(endpoint).or_default()
    }

    fn usable(&self, channel: &ChannelId, endpoint: Endpoint) -> bool {
        let families = self.channels.get(channel);
        let offered = families.is_some_and(|f| endpoint.addr.is_none_or(|a| f.has(a)));
        offered && !self.wrong.contains(&endpoint) && !self.health(channel, endpoint).off
    }

    fn ready(&self, channel: &ChannelId, endpoint: Endpoint) -> bool {
        self.usable(channel, endpoint) && !self.health(channel, endpoint).resting()
    }

    /// Something besides the plain dial of main can carry a connection of this channel.
    fn has_alternative(&self, channel: &ChannelId) -> bool {
        let mut endpoints = self.sites.iter().flat_map(|s| &s.endpoints);
        endpoints.any(|e| *e != PLAIN_MAIN && self.usable(channel, *e))
    }

    /// The fallback: its failures follow the lane's rules, whatever it did before.
    fn is_last_resort(&self, channel: &ChannelId, endpoint: Endpoint) -> bool {
        endpoint == PLAIN_MAIN && !self.has_alternative(channel)
    }

    fn usable_anywhere(&self, kind: SourceKind) -> bool {
        let mut endpoints = self
            .sites
            .iter()
            .filter(|s| s.source.kind == kind)
            .flat_map(|s| &s.endpoints);
        endpoints.any(|e| self.channels.keys().any(|ch| self.usable(ch, *e)))
    }

    fn weigh(&self, channel: &ChannelId, counts: impl Fn(&Endpoint) -> bool) -> Weight {
        let mut weight = Weight::default();
        for (ch, of_channel) in &self.health {
            for (_, health) in of_channel.iter().filter(|(e, _)| counts(e)) {
                weight.leases_everywhere += health.leases;
                if ch == channel {
                    weight.load += health.load();
                    weight.replaced += health.replaced;
                }
            }
        }
        weight
    }

    fn weigh_source(&self, channel: &ChannelId, kind: SourceKind) -> Weight {
        self.weigh(channel, |e| e.kind == kind)
    }

    fn weigh_endpoint(&self, channel: &ChannelId, endpoint: Endpoint) -> Weight {
        self.weigh(channel, |e| *e == endpoint)
    }

    /// The least loaded ready endpoint of a source; ties go to the earlier one in the list.
    fn best_of(&self, channel: &ChannelId, site: &Site) -> Option<Endpoint> {
        let endpoints = site.endpoints.iter().copied();
        endpoints
            .filter(|e| self.ready(channel, *e))
            .min_by_key(|e| self.weigh_endpoint(channel, *e))
    }

    /// The source first, so one with many addresses does not take most connections.
    fn best(&self, channel: &ChannelId) -> Option<Endpoint> {
        let candidates = self.sites.iter().filter_map(|s| self.best_of(channel, s));
        candidates.min_by_key(|e| self.weigh_source(channel, e.kind))
    }

    /// An endpoint of another source, else of the same one, with clearly less load than `own`.
    fn better(&self, channel: &ChannelId, own: Endpoint) -> Option<Endpoint> {
        let gains = |other: &Weight, own: &Weight| other.load + MOVE_GAIN <= own.load;
        let own_source = self.weigh_source(channel, own.kind);
        let elsewhere = self.best(channel).filter(|e| {
            e.kind != own.kind && gains(&self.weigh_source(channel, e.kind), &own_source)
        });
        elsewhere.or_else(|| {
            let site = self.sites.iter().find(|s| s.source.kind == own.kind)?;
            let own_weight = self.weigh_endpoint(channel, own);
            self.best_of(channel, site)
                .filter(|e| gains(&self.weigh_endpoint(channel, *e), &own_weight))
        })
    }

    fn source(&self, kind: SourceKind) -> Option<Arc<Source>> {
        let site = self.sites.iter().find(|s| s.source.kind == kind)?;
        Some(site.source.clone())
    }
}

/// The run's endpoints, shared by all its channels.
pub(crate) struct Endpoints {
    main: Arc<Source>,
    /// Main has its own address list; without one it is only dialed plainly.
    spread: bool,
    state: Mutex<State>,
}

impl Endpoints {
    /// `addrs`: empty when main is not spread.
    pub(crate) fn new(main: Source, addrs: &[SocketAddr]) -> Self {
        let site = Site::new(main, addrs);
        Self {
            main: site.source.clone(),
            spread: !addrs.is_empty(),
            state: Mutex::new(State {
                sites: vec![site],
                ..State::default()
            }),
        }
    }

    pub(crate) fn main(&self) -> &Source {
        &self.main
    }

    /// A mirror passed its check; connections move to it between ranges.
    pub(crate) fn add_mirror(&self, source: Source, addrs: &[SocketAddr]) {
        lock(&self.state).sites.push(Site::new(source, addrs));
    }

    /// Whether a 206 of `source` must also match its validators: mirrors and the addresses of a
    /// spread main may disagree.
    pub(crate) fn compares(&self, source: &Source) -> bool {
        self.spread || source.kind != SourceKind::Main
    }

    /// The channels that carry the run, repeated by the supervisor as they come and go.
    pub(crate) fn set_channels(&self, channels: BTreeMap<ChannelId, Families>) {
        lock(&self.state).channels = channels;
    }

    /// An endpoint for a new connection; `None` while every usable one rests after a strike. With no
    /// other one usable it is the plain dial of main, whose failures follow the lane's rules.
    pub(crate) fn lease(self: &Arc<Self>, channel: &ChannelId) -> Option<Lease> {
        let mut state = lock(&self.state);
        let best = state.best(channel);
        if best.is_none() && state.has_alternative(channel) {
            return None;
        }
        let endpoint = best.unwrap_or(PLAIN_MAIN);
        let source = state.source(endpoint.kind)?;
        state.health_mut(channel, endpoint).leases += 1;
        drop(state);
        Some(Lease {
            endpoints: self.clone(),
            source,
            channel: channel.clone(),
            endpoint,
        })
    }

    /// Addresses of main that served another file.
    pub(crate) fn wrong_addrs(&self) -> Vec<SocketAddr> {
        let state = lock(&self.state);
        let of_main = state.wrong.iter().filter(|e| e.kind == SourceKind::Main);
        of_main.filter_map(|e| e.addr).collect()
    }

    /// Why each accepted mirror is out of use now, `None` = in use. Nothing is known while no channel
    /// carries the run.
    pub(crate) fn mirror_notes(&self) -> BTreeMap<usize, Option<MirrorSkipReason>> {
        let state = lock(&self.state);
        if state.channels.is_empty() {
            return BTreeMap::new();
        }
        let note = |kind| {
            if state.usable_anywhere(kind) {
                None
            } else if state.wrong.iter().any(|e| e.kind == kind) {
                Some(MirrorSkipReason::Changed)
            } else {
                Some(MirrorSkipReason::Failed)
            }
        };
        let kinds = state.sites.iter().map(|s| s.source.kind);
        kinds
            .filter_map(|kind| match kind {
                SourceKind::Main => None,
                SourceKind::Mirror(index) => Some((index, note(kind))),
            })
            .collect()
    }
}

/// A stream's hold on one endpoint, counted as load until dropped.
pub(crate) struct Lease {
    endpoints: Arc<Endpoints>,
    pub(crate) source: Arc<Source>,
    channel: ChannelId,
    endpoint: Endpoint,
}

impl Lease {
    /// `None` = dial like a plain request.
    pub(crate) fn addr(&self) -> Option<SocketAddr> {
        self.endpoint.addr
    }

    /// The plain dial of a spread main, which skips the addresses with another file.
    pub(crate) fn skips_wrong(&self) -> bool {
        self.endpoint == PLAIN_MAIN && self.endpoints.spread
    }

    /// No other endpoint can take over on this channel now.
    pub(crate) fn is_last_resort(&self) -> bool {
        lock(&self.endpoints.state).is_last_resort(&self.channel, self.endpoint)
    }

    /// False once the endpoint went off: the connection must not take another range.
    pub(crate) fn usable(&self) -> bool {
        let state = lock(&self.endpoints.state);
        state.usable(&self.channel, self.endpoint)
            || state.is_last_resort(&self.channel, self.endpoint)
    }

    /// Switches to a clearly less loaded source or address, in one step so that streams don't all
    /// follow. True when it did: the old connection must go.
    pub(crate) fn rebalance(&mut self) -> bool {
        let mut state = lock(&self.endpoints.state);
        let Some(better) = state.better(&self.channel, self.endpoint) else {
            return false;
        };
        let Some(source) = state.source(better.kind) else {
            return false;
        };
        state.health_mut(&self.channel, self.endpoint).leases -= 1;
        state.health_mut(&self.channel, better).leases += 1;
        self.endpoint = better;
        self.source = source;
        true
    }

    fn update(&self, change: impl FnOnce(&mut Health)) {
        change(lock(&self.endpoints.state).health_mut(&self.channel, self.endpoint));
    }

    /// Bytes were written: the endpoint works, though one that just failed still rests.
    pub(crate) fn clear_strikes(&self) {
        self.update(|h| h.strikes = 0);
    }

    pub(crate) fn count_replaced(&self) {
        self.update(|h| h.replaced += 1);
    }

    pub(crate) fn strike(&self) {
        self.update(Health::strike);
    }

    /// A failure to connect or to answer: a refusal or a failed bind won't get better, others may.
    pub(crate) fn failed(&self, err: &EngineError) {
        let hopeless = match err {
            EngineError::BindFailed => true,
            EngineError::HttpStatus(status) => {
                StatusCode::from_u16(*status).is_ok_and(|s| s.is_client_error())
            }
            _ => false,
        };
        if hopeless {
            self.update(|h| h.off = true);
        } else {
            self.strike();
        }
    }

    /// The connection to `addr` served another file: off on every channel. True when main itself may
    /// have changed: it has no address list, or no usable address left. A mirror never says that.
    pub(crate) fn mark_wrong(&self, addr: SocketAddr) -> bool {
        let mut state = lock(&self.endpoints.state);
        if self.source.kind != SourceKind::Main {
            state.wrong.insert(self.endpoint);
            return false;
        }
        state.wrong.insert(Endpoint {
            kind: SourceKind::Main,
            addr: Some(addr),
        });
        !self.endpoints.spread || !state.usable_anywhere(SourceKind::Main)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.update(|h| h.leases -= 1);
    }
}
