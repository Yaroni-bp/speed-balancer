//! Pipe end of contracts/helper-pipe.md: one client, verified by PID (held handle) and a first `hello`
//! token; then the closed message set. Malformed frame, disconnect or 10 s silence → restore, exit.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use sb_core::api::Balancing;
use sb_core::ipc::{
    AppMsg, ChannelSpec, Decoder, HelperErrorCode, HelperMsg, IpcError, PROTOCOL, Token, encode,
    exit, validate_exclusion_keys, validate_specs,
};
use tokio::io::AsyncWriteExt;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::Notify;
use tokio::time::{Instant, timeout, timeout_at};
use winnet::frames::{FrameReadError, read_frame};
use winnet::pipe_security::{self, ClientProcess};

use crate::flows;
use crate::session::{self, Active, ApplyError, Ctx};
use crate::watchdog::{CLIENT_WAIT, HELLO_WAIT, SILENCE_LIMIT};

const HELPER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Frames over the connected pipe.
struct Conn {
    pipe: NamedPipeServer,
    decoder: Decoder<AppMsg>,
}

enum Recv {
    Msg(AppMsg),
    Closed,
    Malformed(IpcError),
}

impl Conn {
    /// Next message; cancel-safe (see [`read_frame`]).
    async fn recv(&mut self) -> Recv {
        let decoder = &mut self.decoder;
        match read_frame(&mut self.pipe, |bytes| decoder.feed(bytes)).await {
            Ok(msg) => Recv::Msg(msg),
            Err(FrameReadError::Frame(e)) => Recv::Malformed(e),
            Err(FrameReadError::Closed | FrameReadError::Io(_)) => Recv::Closed,
        }
    }

    async fn send(&mut self, msg: &HelperMsg) -> bool {
        match encode(msg) {
            Ok(frame) => self.pipe.write_all(&frame).await.is_ok(),
            Err(_) => false,
        }
    }
}

/// How a session ended.
enum End {
    Stop {
        id: u32,
    },
    Disconnected,
    Silent,
    Malformed,
    /// `start` failed: the exit code (10 or 11).
    Failed(u8),
}

/// Everything `run` verified before the pipe exists.
pub struct Launch {
    pub pipe: String,
    /// `--parent-pid`, opened (and its image checked) before anything else.
    pub client: ClientProcess,
    pub token: Token,
    /// A crash snapshot was restored at start (`helloOk.recovered`).
    pub recovered: bool,
}

/// Creates the pipe, waits for the verified client and runs the session. Returns the exit code.
pub async fn serve(ctx: Ctx, launch: Launch) -> u8 {
    let Launch {
        pipe,
        client,
        token,
        recovered,
    } = launch;
    let Some(pipe) = create(&pipe, &client) else {
        return exit::ARGS;
    };
    match timeout(CLIENT_WAIT, pipe.connect()).await {
        Err(_) => return exit::OK,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "pipe connect failed");
            return exit::ARGS;
        }
        Ok(Ok(())) => {}
    }
    if !client_matches(&pipe, &client) {
        return exit::ARGS;
    }
    let mut conn = Conn {
        pipe,
        decoder: Decoder::new(),
    };
    if !handshake(&mut conn, &token, recovered).await {
        return exit::ARGS;
    }
    run(&mut conn, &ctx).await
}

fn create(name: &str, client: &ClientProcess) -> Option<NamedPipeServer> {
    let user = client
        .user_sid()
        .inspect_err(|e| tracing::warn!(error = %e, "client rejected: cannot read its user"))
        .ok()?;
    pipe_security::create_server(name, &user)
        .inspect_err(|e| tracing::warn!(error = %e, "pipe creation failed"))
        .ok()
}

fn client_matches(pipe: &NamedPipeServer, client: &ClientProcess) -> bool {
    let pid = pipe_security::client_pid(pipe).ok();
    let ok = pid == Some(client.pid()) && client.is_alive();
    if !ok {
        tracing::warn!(
            ?pid,
            expected = client.pid(),
            "client rejected: PID mismatch"
        );
    }
    ok
}

/// First frame: `hello` with the exact token (constant-time) within 5 s; otherwise no reply.
async fn handshake(conn: &mut Conn, token: &Token, recovered: bool) -> bool {
    let id = match timeout(HELLO_WAIT, conn.recv()).await {
        Ok(Recv::Msg(AppMsg::Hello { id, token: got, .. })) if got.ct_eq(&token.0) => id,
        Ok(Recv::Msg(AppMsg::Hello { .. })) => return reject("token mismatch"),
        Ok(Recv::Msg(_)) => return reject("first message is not hello"),
        Ok(Recv::Malformed(_)) => return reject("malformed frame"),
        Ok(Recv::Closed) => return reject("closed before hello"),
        Err(_) => return reject("no hello in time"),
    };
    let ok = HelperMsg::HelloOk {
        re: id,
        protocol: PROTOCOL,
        helper_version: HELPER_VERSION.to_owned(),
        recovered,
    };
    conn.send(&ok).await
}

fn reject(reason: &'static str) -> bool {
    tracing::warn!(reason, "client rejected");
    false
}

async fn run(conn: &mut Conn, ctx: &Ctx) -> u8 {
    let mut active: Option<Active> = None;
    // Only app messages move the watchdog; change notifications must not keep a silent app alive.
    let mut deadline = Instant::now() + SILENCE_LIMIT;
    let end = loop {
        let msg = match next_event(conn, active.as_ref(), deadline).await {
            Event::Ipv6Changed => match on_ipv6_change(conn, active.as_mut()).await {
                Some(end) => break end,
                None => continue,
            },
            Event::Silent => break End::Silent,
            Event::Recv(Recv::Closed) => break End::Disconnected,
            Event::Recv(Recv::Malformed(e)) => {
                tracing::warn!(error = %e, "malformed frame");
                break End::Malformed;
            }
            Event::Recv(Recv::Msg(msg)) => msg,
        };
        if let Some(end) = dispatch(conn, ctx, &mut active, msg).await {
            break end;
        }
        // After dispatch: the app sends no pings while it waits for a slow `start` reply (F1).
        deadline = Instant::now() + SILENCE_LIMIT;
    };
    let restored = match active {
        Some(active) => session::finish(ctx, active).await,
        None => true,
    };
    finish_reply(conn, &end, restored).await;
    exit_code(&end, restored)
}

enum Event {
    Recv(Recv),
    Silent,
    Ipv6Changed,
}

/// Next app message, or an IPv6 change while capture is skipped. `recv` is cancel-safe: read
/// bytes go into the decoder before the next await.
async fn next_event(conn: &mut Conn, active: Option<&Active>, deadline: Instant) -> Event {
    let changed = active.and_then(Active::ipv6_changed);
    tokio::select! {
        recv = timeout_at(deadline, conn.recv()) => recv.map_or(Event::Silent, Event::Recv),
        () = wait_changed(changed) => Event::Ipv6Changed,
    }
}

async fn wait_changed(changed: Option<Arc<Notify>>) {
    match changed {
        Some(changed) => changed.notified().await,
        None => std::future::pending().await,
    }
}

async fn finish_reply(conn: &mut Conn, end: &End, restored: bool) {
    if let End::Stop { id } = end {
        conn.send(&HelperMsg::Stopped { re: *id, restored }).await;
    }
    if !restored {
        tracing::warn!("restore failed at the end of the session");
    }
}

fn exit_code(end: &End, restored: bool) -> u8 {
    match end {
        End::Failed(code) => *code,
        _ if !restored => exit::RESTORE,
        _ => exit::OK,
    }
}

/// Handles one message; `Some` ends the session.
async fn dispatch(
    conn: &mut Conn,
    ctx: &Ctx,
    active: &mut Option<Active>,
    msg: AppMsg,
) -> Option<End> {
    if let Some(end) = packet_loop_failed(conn, active.as_ref()).await {
        return Some(end);
    }
    let reply = match msg {
        // A second hello is outside the protocol.
        AppMsg::Hello { .. } => {
            tracing::warn!("second hello; ending the session");
            return Some(End::Malformed);
        }
        AppMsg::Stop { id } => return Some(End::Stop { id }),
        AppMsg::Start {
            id,
            balancing,
            channels,
        } => {
            let req = StartReq {
                id,
                balancing,
                specs: &channels,
            };
            return on_start(conn, ctx, active, req).await;
        }
        AppMsg::Update { id, channels } => {
            let (reply, end) = on_update(ctx, active, id, &channels);
            return send_reply(conn, &reply, end).await;
        }
        AppMsg::SetBalancing { id, balancing } => {
            flows::set_balancing(&ctx.channels, balancing);
            HelperMsg::Ok { re: id }
        }
        AppMsg::SetExclusions { id, keys } => on_set_exclusions(active, id, &keys),
        // Counters are atomics read under the channel lock only; a gated flow never delays this reply.
        AppMsg::Ping { id } => HelperMsg::Pong {
            re: id,
            state: flows::state(&ctx.channels),
            flows: ctx.flows.load(Ordering::Relaxed),
            channel_bytes: flows::channel_bytes(&ctx.channels),
        },
    };
    (!conn.send(&reply).await).then_some(End::Disconnected)
}

/// Checked on every message (pings arrive every 2 s): a dead packet loop behind live capture
/// routes black-holes all traffic, so the session ends with a restore.
async fn packet_loop_failed(conn: &mut Conn, active: Option<&Active>) -> Option<End> {
    if active.is_none_or(Active::packet_loop_alive) {
        return None;
    }
    tracing::warn!("packet loop stopped; ending the session");
    let msg = HelperMsg::error(None, HelperErrorCode::DriverFailed, "packet loop stopped");
    conn.send(&msg).await;
    Some(End::Failed(exit::APPLY))
}

struct StartReq<'a> {
    id: u32,
    balancing: Balancing,
    specs: &'a [ChannelSpec],
}

async fn on_start(
    conn: &mut Conn,
    ctx: &Ctx,
    active: &mut Option<Active>,
    req: StartReq<'_>,
) -> Option<End> {
    let StartReq {
        id,
        balancing,
        specs,
    } = req;
    let (reply, end) = if active.is_some() {
        (
            error(id, HelperErrorCode::BadState, "already started"),
            None,
        )
    } else if let Err(reply) = check_specs(id, specs) {
        (reply, None)
    } else {
        flows::set_balancing(&ctx.channels, balancing);
        match session::start(ctx, specs).await {
            Ok(started) => {
                *active = Some(started);
                (HelperMsg::Ok { re: id }, None)
            }
            Err(e) => apply_failure(Some(id), e),
        }
    };
    send_reply(conn, &reply, end).await
}

/// Sends `reply`; the session ends with `end`, or as disconnected if the send failed.
async fn send_reply(conn: &mut Conn, reply: &HelperMsg, end: Option<End>) -> Option<End> {
    let sent = conn.send(reply).await;
    end.or((!sent).then_some(End::Disconnected))
}

/// A rejected channel set only gets an error reply; a failed IPv6 re-check ends the session.
fn on_update(
    ctx: &Ctx,
    active: &mut Option<Active>,
    id: u32,
    specs: &[ChannelSpec],
) -> (HelperMsg, Option<End>) {
    let Some(running) = active.as_mut() else {
        return (error(id, HelperErrorCode::BadState, "not started"), None);
    };
    let reply = match check_specs(id, specs) {
        Err(reply) => reply,
        Ok(()) => match session::update(ctx, running, specs) {
            Ok(()) => HelperMsg::Ok { re: id },
            Err(e) => apply_failure(Some(id), e).0,
        },
    };
    // Every update re-checks a skipped IPv6 capture, a rejected one included (M1).
    match session::recheck_ipv6(running) {
        Ok(()) => (reply, None),
        Err(e) => apply_failure(Some(id), e),
    }
}

/// Whole replacement set, validated before anything changes: a rejected set leaves the previous one.
/// Only the count is logged (never a key).
fn on_set_exclusions(active: &mut Option<Active>, id: u32, keys: &[String]) -> HelperMsg {
    let Some(running) = active.as_mut() else {
        return error(id, HelperErrorCode::BadState, "not started");
    };
    match validate_exclusion_keys(keys) {
        Ok(set) => {
            running.set_exclusions(set);
            tracing::info!(count = running.exclusion_count(), "exclusion set replaced");
            HelperMsg::Ok { re: id }
        }
        Err(e) => {
            tracing::warn!(error = %e, "invalid exclusion set");
            error(
                id,
                HelperErrorCode::InvalidExclusions,
                "invalid exclusion set",
            )
        }
    }
}

/// A change notification while IPv6 capture is skipped: re-check, and end the session (unsolicited
/// `apply_failed`, as for a dead packet loop) if capture is needed but cannot be added.
async fn on_ipv6_change(conn: &mut Conn, active: Option<&mut Active>) -> Option<End> {
    let err = session::recheck_ipv6(active?).err()?;
    let (reply, end) = apply_failure(None, err);
    conn.send(&reply).await;
    end
}

/// Structural check on every start/update before anything else (CF-2); the live check follows.
fn check_specs(id: u32, specs: &[ChannelSpec]) -> Result<(), HelperMsg> {
    validate_specs(specs).map_err(|e| {
        tracing::warn!(error = %e, "invalid channel specs");
        error(id, HelperErrorCode::InvalidChannels, "invalid channel set")
    })
}

/// Reply for a failed apply (`re` = `None` when no request caused it), and the session end it
/// causes (only adapter/route failures end it).
fn apply_failure(re: Option<u32>, err: ApplyError) -> (HelperMsg, Option<End>) {
    match err {
        ApplyError::Invalid(reason) => {
            tracing::warn!(reason, "invalid channel specs");
            let code = HelperErrorCode::InvalidChannels;
            (HelperMsg::error(re, code, reason), None)
        }
        ApplyError::Driver => (
            HelperMsg::error(re, HelperErrorCode::DriverFailed, "adapter setup failed"),
            Some(End::Failed(exit::DRIVER)),
        ),
        ApplyError::Apply(reason) => (
            HelperMsg::error(re, HelperErrorCode::ApplyFailed, reason),
            Some(End::Failed(exit::APPLY)),
        ),
    }
}

fn error(id: u32, code: HelperErrorCode, detail: &str) -> HelperMsg {
    HelperMsg::error(Some(id), code, detail)
}
