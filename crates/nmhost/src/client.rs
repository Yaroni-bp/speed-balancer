//! Host end of the handoff pipe (contracts/handoff-pipe.md): connect, check the server's image and
//! SID before the first byte, one request, one reply. Every failure ends as "no app".

use std::fs::File;
use std::io::{Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use sb_core::api::HandoffId;
use sb_core::handoff::peer::{APP_EXE, pipe_name};
use sb_core::handoff::{
    AppPresence, AppRefuseReason, AppReply, HostMsg, HostToExt, PipeHandoff, RefuseReason, V1,
};
use sb_core::ipc::{Decoder, encode};
use winnet::pipe_security::{OpenFailure, open_pipe_client, server_process_id};
use winnet::process::{PeerReject, PeerRule};

const RETRY_DELAY: Duration = Duration::from_millis(100);
/// Pipe write + reply read (the app answers within 1 s); a request is forwarded only with this much left.
const EXCHANGE_BUDGET: Duration = Duration::from_millis(1_500);
const READ_CHUNK: usize = 1024;

/// Who we are and the app image the pipe server must have (our sibling).
fn identity() -> Result<PeerRule, NoConn> {
    PeerRule::for_sibling(APP_EXE).map_err(|_| NoConn::Unavailable)
}

enum NoConn {
    /// No pipe at all: the only case in which a handoff may start the app.
    NotRunning,
    /// Busy for too long or any failed call: never start a second app.
    Unavailable,
    /// The pipe server failed the image + SID check; logged as `serverRejected` (R40).
    Rejected(PeerReject),
}

/// Log result of a server-check reject, with its fixed reason.
fn reject_result(reject: PeerReject) -> &'static str {
    match reject {
        PeerReject::Query => "serverRejected reason=query",
        PeerReject::Mismatch => "serverRejected reason=mismatch",
    }
}

/// The reply, plus a server-check reject for the log only: the wire still says `appUnavailable`.
pub struct Answer {
    pub reply: HostToExt,
    pub server_reject: Option<&'static str>,
}

fn server_reject<T>(conn: &Result<T, NoConn>) -> Option<&'static str> {
    match conn {
        Err(NoConn::Rejected(reject)) => Some(reject_result(*reject)),
        _ => None,
    }
}

/// `pong/running` only when the verified app answers `pong`; a ping never starts the app.
/// `deadline` = the end of the host's whole run (native-messaging.md §Time budget).
pub fn ping(deadline: Instant) -> Answer {
    let conn = identity().and_then(|id| connect(&id, false, deadline));
    let server_reject = server_reject(&conn);
    let reply = conn
        .ok()
        .and_then(|pipe| exchange(pipe, HostMsg::Ping {}, deadline));
    let app = match reply {
        Some(AppReply::Pong {}) => AppPresence::Running,
        _ => AppPresence::NotRunning,
    };
    Answer {
        reply: HostToExt::Pong { v: V1, app },
        server_reject,
    }
}

/// Forwards a validated handoff, starting the app first when no pipe exists.
pub fn handoff(h: PipeHandoff, deadline: Instant) -> Answer {
    let id = h.id.clone();
    let conn = identity().and_then(|rule| connect_or_start(&rule, deadline));
    let server_reject = server_reject(&conn);
    let Ok(pipe) = conn else {
        let reply = refused(id, RefuseReason::AppUnavailable);
        return Answer {
            reply,
            server_reject,
        };
    };
    // The reply carries our validated id, never the app's.
    let reply = match exchange(pipe, HostMsg::Handoff(h), deadline) {
        Some(AppReply::Accepted { .. }) => HostToExt::Accepted { v: V1, id },
        Some(AppReply::Refused { reason, .. }) => refused(id, app_reason(reason)),
        _ => refused(id, RefuseReason::AppUnavailable),
    };
    Answer {
        reply,
        server_reject,
    }
}

fn connect_or_start(rule: &PeerRule, deadline: Instant) -> Result<File, NoConn> {
    match connect(rule, false, deadline) {
        Err(NoConn::NotRunning) => {
            crate::launch::start_app(rule).map_err(|_| NoConn::Unavailable)?;
            connect(rule, true, deadline)
        }
        other => other,
    }
}

/// `after_start`: keep retrying a missing pipe; otherwise a missing pipe is final. Retries stop
/// early enough to leave the exchange its whole budget.
fn connect(rule: &PeerRule, after_start: bool, deadline: Instant) -> Result<File, NoConn> {
    let name = pipe_name(rule.sid());
    let deadline = deadline
        .checked_sub(EXCHANGE_BUDGET)
        .unwrap_or_else(Instant::now);
    loop {
        let failure = match open_pipe_client(&name) {
            Ok(pipe) => return verify_server(rule, pipe),
            Err(e) => OpenFailure::of(&e),
        };
        // A busy pipe means the app runs: wait instead of starting a second one.
        let retry = match failure {
            OpenFailure::NoPipe if !after_start => return Err(NoConn::NotRunning),
            OpenFailure::NoPipe | OpenFailure::Busy => true,
            OpenFailure::Other => false,
        };
        if !retry || Instant::now() >= deadline {
            return Err(NoConn::Unavailable);
        }
        thread::sleep(RETRY_DELAY);
    }
}

/// Image and SID come from one handle on the server PID; the pipe is dropped unused on mismatch.
fn verify_server(rule: &PeerRule, pipe: File) -> Result<File, NoConn> {
    let pid = server_process_id(&pipe).map_err(|_| NoConn::Rejected(PeerReject::Query))?;
    rule.check(pid).map_err(NoConn::Rejected)?;
    Ok(pipe)
}

/// One request and its reply within `EXCHANGE_BUDGET`; not sent at all when less is left, so an
/// `accepted` never arrives after the extension's fallback.
fn exchange(mut pipe: File, msg: HostMsg, deadline: Instant) -> Option<AppReply> {
    if deadline.saturating_duration_since(Instant::now()) < EXCHANGE_BUDGET {
        return None;
    }
    crate::with_deadline(EXCHANGE_BUDGET, move || {
        pipe.write_all(&encode(&msg).ok()?).ok()?;
        read_reply(&mut pipe)
    })
}

fn read_reply(pipe: &mut File) -> Option<AppReply> {
    let mut decoder = Decoder::<AppReply>::new();
    let mut chunk = [0u8; READ_CHUNK];
    loop {
        let n = pipe.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(reply) = decoder.feed(&chunk[..n]).ok()? {
            return Some(reply);
        }
    }
}

fn refused(id: HandoffId, reason: RefuseReason) -> HostToExt {
    HostToExt::Refused {
        v: V1,
        id: Some(id),
        reason,
    }
}

fn app_reason(reason: AppRefuseReason) -> RefuseReason {
    match reason {
        AppRefuseReason::Invalid => RefuseReason::Invalid,
        AppRefuseReason::RateLimited => RefuseReason::RateLimited,
        AppRefuseReason::QueueFull => RefuseReason::QueueFull,
    }
}

/// Log name of a refuse reason (fixed text, never request data).
pub fn reason_name(reason: RefuseReason) -> &'static str {
    match reason {
        RefuseReason::Invalid => "invalid",
        RefuseReason::RateLimited => "rateLimited",
        RefuseReason::QueueFull => "queueFull",
        RefuseReason::AppUnavailable => "appUnavailable",
    }
}
