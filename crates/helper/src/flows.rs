//! System-wide data path (FR-018/019): ipstack terminates each TUN flow, `sb_core::flow::Assigner`
//! picks a channel (excluded apps per L06), the flow is re-dialed pinned to it. Only outbound sockets.

use std::collections::HashMap;
use std::net::{SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use ipstack::{IpStack, IpStackConfig, IpStackStream, IpStackTcpStream, IpStackUdpStream};
use sb_core::api::Balancing;
use sb_core::exclusions::ExclusionKey;
use sb_core::flow::{Assigner, closing_luids};
use sb_core::ipc::{ChannelBytes, ChannelSpec, HelperState};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::task::{JoinHandle, JoinSet};
use winnet::owner::Proto;
use winnet::pinned::{self, Egress};

use crate::gate::{self, CloseSignal, Lane, Meter};
use crate::owner::Owners;
use crate::tun::{TUN_ADDR, TUN_MTU, TunIo};

/// Upper bound of concurrent relayed flows; the elevated helper sees all system traffic.
const MAX_FLOWS: u32 = 8192;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A UDP flow without a datagram either way for this long ends (DHT opens one per peer).
const UDP_IDLE: Duration = Duration::from_secs(30);
/// A datagram larger than the TUN MTU cannot go back into the TUN unfragmented anyway; this keeps
/// thousands of DHT flows from holding 64 KiB buffers each.
const MAX_DATAGRAM: usize = TUN_MTU as usize;
/// Per-direction TCP copy buffer (as `copy_bidirectional` had), so 8192 flows stay near 128 MiB.
const TCP_BUF: usize = 8 * 1024;
/// A flow closed by `closeFlows` gets this long to send the app a FIN before the stream is dropped.
const CLOSE_FIN_WAIT: Duration = Duration::from_millis(200);

/// Where a channel's flows go out, and the state they share.
struct Route {
    egress: Egress,
    lane: Arc<Lane>,
}

/// Channel set shared by the pipe session (writes) and the packet loop (reads).
pub struct Channels {
    assigner: Assigner,
    /// The last applied set: each LUID's previous `closeFlows` flag and the `pong` order.
    specs: Vec<ChannelSpec>,
    /// Current set by IPv4 interface index.
    routes: HashMap<u32, Route>,
    /// Lanes of removed channels that still have open flows: reused (zeroed) if the LUID comes back,
    /// so a later `closeFlows` on it reaches those flows too.
    retired: HashMap<u64, Weak<Lane>>,
}

pub type SharedChannels = Arc<Mutex<Channels>>;

pub fn shared(balancing: Balancing) -> SharedChannels {
    Arc::new(Mutex::new(Channels {
        assigner: Assigner::new(balancing),
        specs: Vec::new(),
        routes: HashMap::new(),
        retired: HashMap::new(),
    }))
}

fn lock(shared: &SharedChannels) -> std::sync::MutexGuard<'_, Channels> {
    // A panic anywhere aborts the helper (panic hook), so a poisoned lock is never observed in use.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Channels {
    /// Keeps the lane of every LUID still present; added or re-added LUIDs count from zero.
    fn rebuild_routes(&mut self, specs: &[ChannelSpec], egress: &HashMap<u32, Egress>) {
        let mut old: HashMap<u64, Arc<Lane>> = self
            .routes
            .drain()
            .map(|(_, route)| (route.lane.luid(), route.lane))
            .collect();
        for spec in specs {
            let lane = match old.remove(&spec.luid) {
                Some(lane) => lane,
                None => self.revive(spec.luid),
            };
            lane.set_limit(spec.limit_bps);
            if let Some(exit) = egress.get(&spec.if_index) {
                let route = Route {
                    egress: *exit,
                    lane,
                };
                self.routes.insert(spec.if_index, route);
            }
        }
        for (luid, lane) in old {
            self.retired.insert(luid, Arc::downgrade(&lane));
        }
        self.retired.retain(|_, lane| lane.strong_count() > 0);
    }

    fn revive(&mut self, luid: u64) -> Arc<Lane> {
        let Some(lane) = self.retired.remove(&luid).and_then(|l| l.upgrade()) else {
            return Lane::new(luid);
        };
        lane.zero();
        lane
    }

    /// `closeFlows` edge: ends this LUID's open flows and forgets its sticky entries; nothing else.
    fn close(&mut self, luid: u64) {
        self.assigner.forget(luid);
        let route = self.routes.values().find(|r| r.lane.luid() == luid);
        let closed = route.map_or(0, |r| r.lane.close_flows());
        tracing::info!(luid, closed, "closeFlows: channel flows closed");
    }
}

/// Drops any previous channels, lanes and counters: `channelBytes` start at 0 with each `start`.
pub fn reset(shared: &SharedChannels) {
    let mut ch = lock(shared);
    ch.specs.clear();
    ch.routes.clear();
    ch.retired.clear();
    ch.assigner.set_exclusions(Vec::new());
}

/// `setExclusions`: replaces the excluded set (validated keys) for new flows; returns its size.
pub fn set_exclusions(shared: &SharedChannels, keys: Vec<ExclusionKey>) -> usize {
    let mut ch = lock(shared);
    ch.assigner.set_exclusions(keys);
    ch.assigner.exclusion_count()
}

fn exclusions_active(shared: &SharedChannels) -> bool {
    lock(shared).assigner.exclusion_count() > 0
}

fn is_excluded(shared: &SharedChannels, app: &ExclusionKey) -> bool {
    lock(shared).assigner.excludes(app)
}

/// Applies a validated, live-checked set; `egress` maps each spec's IPv4 interface index to its exit.
/// Open flows stay on their channel; only a `closeFlows` edge closes them (helper-pipe.md).
pub fn set_channels(shared: &SharedChannels, specs: &[ChannelSpec], egress: &HashMap<u32, Egress>) {
    let mut ch = lock(shared);
    let closing = closing_luids(&ch.specs, specs);
    ch.rebuild_routes(specs, egress);
    ch.assigner.set_channels(specs);
    for luid in closing {
        ch.close(luid);
    }
    ch.specs = specs.to_vec();
}

/// The set the last `start`/`update` applied.
pub fn current_specs(shared: &SharedChannels) -> Vec<ChannelSpec> {
    lock(shared).specs.clone()
}

pub fn set_balancing(shared: &SharedChannels, balancing: Balancing) {
    lock(shared).assigner.set_balancing(balancing);
}

pub fn state(shared: &SharedChannels) -> HelperState {
    lock(shared).assigner.state()
}

/// `pong.channelBytes`: one entry per LUID of the current set, cumulative since `start`.
pub fn channel_bytes(shared: &SharedChannels) -> Vec<ChannelBytes> {
    let ch = lock(shared);
    ch.specs
        .iter()
        .filter_map(|spec| ch.routes.get(&spec.if_index))
        .map(|route| route.lane.bytes())
        .collect()
}

/// Channel for a new flow. It subscribes to the lane's close signal under the lock `closeFlows` runs
/// under, so no flow can start between a close and its subscription.
fn pick(
    shared: &SharedChannels,
    remote: SocketAddr,
    app: Option<&ExclusionKey>,
) -> Option<(Egress, Arc<Lane>, CloseSignal)> {
    let mut ch = lock(shared);
    let index = ch.assigner.assign_for(remote, app, Instant::now())?;
    let route = ch.routes.get(&index)?;
    let signal = route.lane.subscribe();
    Some((route.egress, Arc::clone(&route.lane), signal))
}

/// What the packet loop shares with every flow task.
#[derive(Clone)]
struct LoopCtx {
    shared: SharedChannels,
    owners: Arc<Owners>,
    count: Arc<AtomicU32>,
}

/// Starts the packet loop on `io`; aborting the handle stops every flow and releases the TUN.
/// `owners` is this session's lookup state and goes with the loop.
pub fn spawn(
    io: TunIo,
    shared: SharedChannels,
    owners: Arc<Owners>,
    count: Arc<AtomicU32>,
) -> JoinHandle<()> {
    let ctx = LoopCtx {
        shared,
        owners,
        count,
    };
    tokio::spawn(accept_loop(io, ctx))
}

async fn accept_loop(io: TunIo, ctx: LoopCtx) {
    let mut config = IpStackConfig::default();
    config.mtu_unchecked(TUN_MTU).udp_timeout(UDP_IDLE);
    let mut stack = IpStack::new(config, io);
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            stream = stack.accept() => match stream {
                Ok(stream) => start_flow(stream, &ctx, &mut tasks),
                Err(_) => break,
            },
            Some(_) = tasks.join_next() => {}
        }
    }
}

/// The owner lookup and the channel pick run in the flow's own task, so they never hold the packet loop.
fn start_flow(stream: IpStackStream, ctx: &LoopCtx, tasks: &mut JoinSet<()>) {
    let remote = match &stream {
        IpStackStream::Tcp(t) => t.peer_addr(),
        IpStackStream::Udp(u) => u.peer_addr(),
        // ICMP and unparsed packets are not relayed.
        _ => return,
    };
    let Some(remote) = relayable(remote) else {
        return;
    };
    let Some(guard) = FlowGuard::take(&ctx.count) else {
        return;
    };
    tasks.spawn(run_flow(stream, ctx.clone(), remote, guard));
}

async fn run_flow(stream: IpStackStream, ctx: LoopCtx, remote: SocketAddrV4, guard: FlowGuard) {
    let app = app_key(&ctx, &stream).await;
    let Some((egress, lane, signal)) = pick(&ctx.shared, SocketAddr::V4(remote), app.as_ref())
    else {
        return;
    };
    let flow = Flow {
        remote,
        egress,
        lane,
        signal,
        _guard: guard,
    };
    match stream {
        IpStackStream::Tcp(t) => relay_tcp(t, flow).await,
        IpStackStream::Udp(u) => relay_udp(u, flow).await,
        _ => {}
    }
}

/// Key of an excluded app owning the flow; `None` (normal rule) with no exclusions, on any lookup
/// failure or for an app not in the set.
async fn app_key(ctx: &LoopCtx, stream: &IpStackStream) -> Option<ExclusionKey> {
    if !exclusions_active(&ctx.shared) {
        return None;
    }
    // The app's end of the flow is the packet source: ipstack's local address.
    let (proto, port) = match stream {
        IpStackStream::Tcp(t) => (Proto::Tcp, t.local_addr().port()),
        IpStackStream::Udp(u) => (Proto::Udp, u.local_addr().port()),
        _ => return None,
    };
    let app = ctx.owners.key_of(proto, port).await?;
    let excluded = is_excluded(&ctx.shared, &app);
    if excluded {
        ctx.owners.count_excluded();
    }
    excluded.then_some(app)
}

/// IPv4 unicast destinations outside the TUN subnet (IPv6 is rejected before ipstack, D27).
fn relayable(remote: SocketAddr) -> Option<SocketAddrV4> {
    let SocketAddr::V4(v4) = remote else {
        return None;
    };
    let ip = *v4.ip();
    let own_subnet = ip.octets()[..3] == TUN_ADDR.octets()[..3];
    let special = ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || ip.is_broadcast();
    (!own_subnet && !special && v4.port() != 0).then_some(v4)
}

/// Counts an open flow for `pong.flows`; refuses past [`MAX_FLOWS`].
struct FlowGuard(Arc<AtomicU32>);

impl FlowGuard {
    fn take(count: &Arc<AtomicU32>) -> Option<Self> {
        let prev = count.fetch_add(1, Ordering::Relaxed);
        let guard = Self(Arc::clone(count));
        (prev < MAX_FLOWS).then_some(guard)
    }
}

impl Drop for FlowGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// One relayed flow: its destination, exit and channel lane.
struct Flow {
    remote: SocketAddrV4,
    egress: Egress,
    lane: Arc<Lane>,
    signal: CloseSignal,
    _guard: FlowGuard,
}

/// Both directions run until each side ends (half-close kept) or the channel's `closeFlows` fires; a
/// closed flow sends the app a FIN when ipstack can, then the stream is dropped.
async fn relay_tcp(inbound: IpStackTcpStream, mut flow: Flow) {
    let connect = pinned::tcp_connect(flow.remote, flow.egress, CONNECT_TIMEOUT);
    // A channel closed while the flow connects never gets it.
    let connected = tokio::select! {
        connected = connect => connected.ok(),
        () = gate::closed(&mut flow.signal) => None,
    };
    let Some(mut outbound) = connected else {
        return;
    };
    let (mut in_r, mut in_w) = tokio::io::split(inbound);
    let (mut out_r, mut out_w) = outbound.split();
    let mut meter = Meter::new(Arc::clone(&flow.lane));
    let lane = &flow.lane;
    let relay = async {
        tokio::try_join!(
            upload(&mut in_r, &mut out_w, lane),
            download(&mut out_r, &mut in_w, &mut meter),
        )
    };
    let closed = tokio::select! {
        _ = relay => false,
        () = gate::closed(&mut flow.signal) => true,
    };
    if closed {
        // Remote side first, so the metered link stops receiving during the FIN wait (SEC-T052 L1).
        drop(outbound);
        let _ = tokio::time::timeout(CLOSE_FIN_WAIT, in_w.shutdown()).await;
    }
}

/// TUN -> remote: ungated, counted as `tx`.
async fn upload<R, W>(from: &mut R, to: &mut W, lane: &Lane) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; TCP_BUF];
    loop {
        let n = from.read(&mut buf).await?;
        if n == 0 {
            return to.shutdown().await;
        }
        to.write_all(&buf[..n]).await?;
        lane.add_tx(n);
    }
}

/// Remote -> TUN: each read waits on the channel gate first (backpressure, nothing buffered), counted
/// as `rx`.
async fn download<R, W>(from: &mut R, to: &mut W, meter: &mut Meter) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; TCP_BUF];
    loop {
        let want = meter.allowance().await.min(buf.len());
        let n = from.read(&mut buf[..want]).await?;
        if n == 0 {
            return to.shutdown().await;
        }
        to.write_all(&buf[..n]).await?;
        meter.received(n);
    }
}

async fn relay_udp(inbound: IpStackUdpStream, mut flow: Flow) {
    let Ok(socket) = pinned::udp_connect(flow.remote, flow.egress) else {
        return;
    };
    let meter = Meter::new(Arc::clone(&flow.lane));
    tokio::select! {
        () = udp_loop(inbound, &socket, meter) => {}
        () = gate::closed(&mut flow.signal) => {}
    }
}

/// Datagrams both ways until either side fails or the flow idles; remote -> TUN waits on the gate.
async fn udp_loop(mut inbound: IpStackUdpStream, socket: &UdpSocket, mut meter: Meter) {
    let (mut up, mut down) = (vec![0u8; MAX_DATAGRAM], vec![0u8; MAX_DATAGRAM]);
    loop {
        let step = async {
            tokio::select! {
                read = inbound.read(&mut up) => forward_up(read, &up, socket, meter.lane()).await,
                recv = gated_recv(socket, &mut down, &mut meter) => match recv {
                    Ok(n) => inbound.write_all(&down[..n]).await.is_ok(),
                    Err(_) => false,
                },
            }
        };
        if !matches!(tokio::time::timeout(UDP_IDLE, step).await, Ok(true)) {
            return;
        }
    }
}

/// One TUN → remote datagram of `read` bytes in `up`; false (end of flow) on EOF or any error.
async fn forward_up(
    read: std::io::Result<usize>,
    up: &[u8],
    socket: &UdpSocket,
    lane: &Lane,
) -> bool {
    let n = match read {
        Ok(n) if n > 0 => n,
        _ => return false,
    };
    let sent = socket.send(&up[..n]).await.is_ok();
    if sent {
        lane.add_tx(n);
    }
    sent
}

/// One whole datagram once the gate allows (a datagram is never cut to the remaining credit).
async fn gated_recv(
    socket: &UdpSocket,
    buf: &mut [u8],
    meter: &mut Meter,
) -> std::io::Result<usize> {
    meter.allowance().await;
    let n = socket.recv(buf).await?;
    meter.received(n);
    Ok(n)
}
