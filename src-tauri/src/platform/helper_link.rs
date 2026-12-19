//! One System-wide session's pipe (contracts/helper-pipe.md): `hello` + `start`, then an actor task
//! that owns the connection. Only the actor writes frames, so a dropped caller future (the engine's
//! stop timeout) never leaves half a frame; when the actor ends, the pipe closes and the helper restores.

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use sb_core::api::{Balancing, ErrorCode};
use sb_core::exclusions::ExclusionKey;
use sb_core::ipc::{
    AppMsg, ChannelBytes, ChannelSpec, HelperErrorCode, HelperMsg, PROTOCOL, Token,
};
use sb_engine::platform::StartSpec;
use sb_engine::{Engine, EngineError};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until, timeout_at};
use winnet::elevate::ChildHandle;
use winnet::pipe_client::{PipeConn, PipeError};

const PING_EVERY: Duration = Duration::from_secs(2);
const PONG_TIMEOUT: Duration = Duration::from_secs(6);
const HELLO_WAIT: Duration = Duration::from_secs(10);
/// The first start installs the Wintun driver, which can take long; no pong deadline applies meanwhile.
const START_WAIT: Duration = Duration::from_secs(180);
const REPLY_WAIT: Duration = Duration::from_secs(10);
const STOPPED_WAIT: Duration = Duration::from_secs(5);
const EXIT_POLL: Duration = Duration::from_millis(500);
const REQUEST_QUEUE: usize = 4;

/// The engine, set once after it is built (it owns this platform, so only a weak link).
pub type EngineSlot = Arc<OnceLock<Weak<Engine>>>;
/// `channelBytes` of the latest pong; replaced whole, never partially applied.
pub type BytesSlot = Arc<Mutex<Vec<ChannelBytes>>>;

pub enum Cmd {
    Update(Vec<ChannelSpec>),
    SetBalancing(Balancing),
    SetExclusions(Vec<ExclusionKey>),
    Stop,
}

impl Cmd {
    fn into_msg(self, id: u32) -> AppMsg {
        match self {
            Self::Update(channels) => AppMsg::Update { id, channels },
            Self::SetBalancing(balancing) => AppMsg::SetBalancing { id, balancing },
            Self::SetExclusions(keys) => AppMsg::SetExclusions {
                id,
                keys: keys.iter().map(|k| k.as_str().to_owned()).collect(),
            },
            Self::Stop => AppMsg::Stop { id },
        }
    }
}

type Reply = oneshot::Sender<Result<(), EngineError>>;

/// Handle to the running actor; dropping it ends the session (pipe closed → helper restores).
pub struct Link {
    tx: mpsc::Sender<(Cmd, Reply)>,
}

impl Link {
    pub async fn request(&self, cmd: Cmd) -> Result<(), EngineError> {
        let (reply, answer) = oneshot::channel();
        self.tx.send((cmd, reply)).await.map_err(|_| lost())?;
        answer.await.map_err(|_| lost())?
    }
}

fn lost() -> EngineError {
    ErrorCode::HelperLost.into()
}

/// Fixed reason codes only: never the token, argv or OS text (SECURITY C3).
pub fn failed(reason: &'static str) -> EngineError {
    EngineError::HelperFailed(reason.to_owned())
}

fn pipe_error(err: PipeError) -> EngineError {
    EngineError::App(err.into())
}

fn helper_error(code: HelperErrorCode) -> EngineError {
    match code {
        HelperErrorCode::DriverFailed => ErrorCode::DriverFailed.into(),
        HelperErrorCode::InvalidChannels => failed("invalid_channels"),
        HelperErrorCode::InvalidExclusions => failed("invalid_exclusions"),
        HelperErrorCode::ApplyFailed => failed("apply_failed"),
        HelperErrorCode::RestoreFailed => failed("restore_failed"),
        HelperErrorCode::BadState => failed("bad_state"),
    }
}

/// The verified connection plus the context every log line needs.
pub struct Pipe {
    conn: PipeConn,
    next_id: u32,
    child: Arc<ChildHandle>,
    session_id: String,
    /// A frame arrived during the last `call`; any frame, an `error` reply included, is a sign of life.
    heard: bool,
}

impl Pipe {
    pub fn new(conn: PipeConn, child: Arc<ChildHandle>, session_id: String) -> Self {
        Self {
            conn,
            next_id: 1,
            child,
            session_id,
            heard: false,
        }
    }

    async fn send(&mut self, build: impl FnOnce(u32) -> AppMsg) -> Result<u32, EngineError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.conn.send(&build(id)).await.map_err(pipe_error)?;
        Ok(id)
    }

    /// The reply to `id` (pongs and stale replies are skipped); a helper `error` becomes `Err`.
    async fn reply(&mut self, id: u32, wait: Duration) -> Result<HelperMsg, EngineError> {
        let deadline = Instant::now() + wait;
        loop {
            let msg = timeout_at(deadline, self.conn.recv())
                .await
                .map_err(|_| failed("reply_timeout"))?
                .map_err(pipe_error)?;
            self.heard = true;
            match msg {
                HelperMsg::Error { re, code, .. } if re.is_none() || re == Some(id) => {
                    return Err(helper_error(code));
                }
                HelperMsg::HelloOk { re, .. }
                | HelperMsg::Ok { re }
                | HelperMsg::Stopped { re, .. }
                    if re == id =>
                {
                    return Ok(msg);
                }
                _ => {}
            }
        }
    }

    async fn call(&mut self, cmd: Cmd, wait: Duration) -> Result<HelperMsg, EngineError> {
        self.heard = false;
        let id = self.send(|id| cmd.into_msg(id)).await?;
        self.reply(id, wait).await
    }
}

/// `hello` + `start`; on success the actor takes over the pipe.
pub async fn open(
    mut pipe: Pipe,
    token: Token,
    spec: &StartSpec,
    slots: (EngineSlot, BytesSlot),
) -> Result<Link, EngineError> {
    if let Err(e) = handshake(&mut pipe, token, spec).await {
        let Pipe {
            conn,
            child,
            session_id,
            ..
        } = pipe;
        drop(conn);
        tokio::spawn(log_exit(child, session_id));
        return Err(e);
    }
    let (tx, rx) = mpsc::channel(REQUEST_QUEUE);
    tokio::spawn(run(pipe, rx, slots));
    Ok(Link { tx })
}

async fn handshake(pipe: &mut Pipe, token: Token, spec: &StartSpec) -> Result<(), EngineError> {
    let id = pipe
        .send(|id| AppMsg::Hello {
            id,
            protocol: PROTOCOL,
            token,
        })
        .await?;
    let HelperMsg::HelloOk {
        protocol: PROTOCOL,
        recovered,
        ..
    } = pipe.reply(id, HELLO_WAIT).await?
    else {
        return Err(failed("protocol"));
    };
    tracing::info!(session_id = %pipe.session_id, recovered, "helper connected");
    let (balancing, channels) = (spec.balancing, spec.channels.clone());
    let id = pipe
        .send(|id| AppMsg::Start {
            id,
            balancing,
            channels,
        })
        .await?;
    pipe.reply(id, START_WAIT).await.map(drop)
}

/// Why the actor ended.
enum End {
    Stopped,
    /// The app dropped the link (new start or quit).
    Dropped,
    Lost(&'static str),
}

enum Step {
    Ping,
    Msg(Result<HelperMsg, PipeError>),
    Req(Option<(Cmd, Reply)>),
    NoPong,
}

async fn run(
    mut pipe: Pipe,
    mut rx: mpsc::Receiver<(Cmd, Reply)>,
    (engine, bytes): (EngineSlot, BytesSlot),
) {
    let end = serve(&mut pipe, &mut rx, &bytes).await;
    let Pipe {
        conn,
        child,
        session_id,
        ..
    } = pipe;
    drop(conn);
    if let End::Lost(reason) = end {
        tracing::warn!(%session_id, reason, "helper lost");
        // Unelevated: the engine marks the session failed and runs the read-only leftover check.
        if let Some(engine) = engine.get().and_then(Weak::upgrade) {
            tokio::spawn(async move { engine.on_helper_lost().await });
        }
    }
    log_exit(child, session_id).await;
}

/// Pings every 2 s; no message for 6 s, EOF or a write failure = lost.
async fn serve(pipe: &mut Pipe, rx: &mut mpsc::Receiver<(Cmd, Reply)>, bytes: &BytesSlot) -> End {
    let mut ping = interval(PING_EVERY);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut alive_until = Instant::now() + PONG_TIMEOUT;
    loop {
        // Every branch is cancel-safe; frames are written only after `select!` returns.
        let step = tokio::select! {
            _ = ping.tick() => Step::Ping,
            msg = pipe.conn.recv() => Step::Msg(msg),
            req = rx.recv() => Step::Req(req),
            () = sleep_until(alive_until) => Step::NoPong,
        };
        // Ok(true) = the helper was heard from, which restarts the 6 s deadline.
        let outcome = match step {
            Step::Ping => match pipe.send(|id| AppMsg::Ping { id }).await {
                Ok(_) => Ok(false),
                Err(_) => Err(StepEnd::Lost),
            },
            Step::Msg(Ok(msg)) => {
                keep_channel_bytes(msg, bytes);
                Ok(true)
            }
            Step::Msg(Err(_)) => return End::Lost("pipe_closed"),
            Step::NoPong => return End::Lost("no_pong"),
            Step::Req(None) => return End::Dropped,
            Step::Req(Some((cmd, reply))) => handle_request(pipe, cmd, reply).await,
        };
        match outcome {
            Ok(true) => alive_until = Instant::now() + PONG_TIMEOUT,
            Ok(false) => {}
            Err(StepEnd::Stopped) => return End::Stopped,
            Err(StepEnd::Lost) => return End::Lost("pipe_io"),
        }
    }
}

/// The decoder already checked the list (≤ 16 entries, unique LUIDs); a bad pong ends the link
/// as lost and never gets here, so the slot is only ever replaced whole.
fn keep_channel_bytes(msg: HelperMsg, bytes: &BytesSlot) {
    if let HelperMsg::Pong { channel_bytes, .. } = msg {
        *bytes.lock().unwrap_or_else(PoisonError::into_inner) = channel_bytes;
    }
}

enum StepEnd {
    Stopped,
    Lost,
}

/// Runs one request; `stop` ends the session whether or not the helper answers in time.
async fn handle_request(pipe: &mut Pipe, cmd: Cmd, reply: Reply) -> Result<bool, StepEnd> {
    let stopping = matches!(cmd, Cmd::Stop);
    let wait = if stopping { STOPPED_WAIT } else { REPLY_WAIT };
    let mut result = pipe.call(cmd, wait).await;
    if let (true, Ok(HelperMsg::Stopped { restored, .. })) = (stopping, &result) {
        let restored = *restored;
        tracing::info!(session_id = %pipe.session_id, restored, "helper stopped");
        // The helper kept its snapshot: the session ends in `error` and the engine checks leftovers.
        if !restored {
            result = Err(failed("restore_failed"));
        }
    }
    // Pipe read/write failures arrive as `App` errors; a helper `error` reply still means it is alive.
    let pipe_broken = matches!(&result, Err(EngineError::App(_)));
    let heard = pipe.heard;
    let _ = reply.send(result.map(drop));
    if stopping {
        Err(StepEnd::Stopped)
    } else if pipe_broken {
        Err(StepEnd::Lost)
    } else {
        Ok(heard)
    }
}

/// Logs the helper's exit code with the session id (2/10/11/12/13 per helper-pipe.md). Runs in a
/// detached task with no cutoff, so a late exit 12 after a slow restore is still recorded.
pub async fn log_exit(child: Arc<ChildHandle>, session_id: String) {
    match child.exited(EXIT_POLL, None).await {
        Ok(Some(0)) => tracing::info!(%session_id, "helper exited"),
        Ok(Some(code)) => tracing::warn!(%session_id, code, "helper exited with an error"),
        Ok(None) | Err(_) => {}
    }
}
