//! Browser native-messaging host `sb-nmhost.exe` (contracts/native-messaging.md, handoff-pipe.md):
//! origin check → one stdio request → validate → handoff pipe to the app → one reply → exit.
#![cfg_attr(windows, windows_subsystem = "console")]

#[cfg(windows)]
mod client;
#[cfg(windows)]
mod launch;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod stdio;

/// Exit code for an unknown origin or bad arguments (native-messaging.md §Host start).
const EXIT_REFUSED: i32 = 2;

/// Whole run, process start to reply: below the extension's 10 s fallback with ≥ 3 s margin.
#[cfg(windows)]
const TOTAL_BUDGET: std::time::Duration = std::time::Duration::from_secs(7);

#[cfg(windows)]
fn main() {
    let started = std::time::Instant::now();
    // Before anything can load a DLL: only System32 and the host's own (admin-only) dir.
    if winnet::process::harden_dll_search().is_err() {
        std::process::exit(EXIT_REFUSED);
    }
    std::process::exit(app::run(started));
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(EXIT_REFUSED);
}

#[cfg(windows)]
mod app {
    use std::time::Instant;

    use sb_core::handoff::{
        AppPresence, HostToExt, Refuse, Validated, origin_from_argv, origins, parse_request,
        validate,
    };

    use crate::{EXIT_REFUSED, TOTAL_BUDGET, client, log, stdio};

    const EXIT_OK: i32 = 0;
    /// The reply could not be written (the browser went away).
    const EXIT_WRITE_FAILED: i32 = 1;

    pub fn run(started: Instant) -> i32 {
        let mut log = log::open();
        if !origin_ok() {
            log.line("start", "badOrigin", started);
            return EXIT_REFUSED;
        }
        let (kind, answer) = respond(started + TOTAL_BUDGET);
        let written = stdio::write_reply(&answer.reply).is_ok();
        // A server-check reject is told apart in the log only; the wire says `appUnavailable` (R40).
        let result = answer
            .server_reject
            .unwrap_or_else(|| result_name(&answer.reply));
        log.line(kind, result, started);
        if written { EXIT_OK } else { EXIT_WRITE_FAILED }
    }

    /// Checked before stdin is touched; a non-UTF-8 argument refuses the start.
    fn origin_ok() -> bool {
        let argv: Result<Vec<String>, _> = std::env::args_os().map(|a| a.into_string()).collect();
        argv.is_ok_and(|argv| origin_from_argv(&argv).is_some_and(origins::is_allowed))
    }

    fn respond(deadline: Instant) -> (&'static str, client::Answer) {
        let plain = |reply| client::Answer {
            reply,
            server_reject: None,
        };
        let Some(body) = stdio::read_request() else {
            return ("frame", plain(Refuse.reply()));
        };
        match parse_request(&body).and_then(|msg| validate(&msg)) {
            Ok(Validated::Ping) => ("ping", client::ping(deadline)),
            Ok(Validated::Handoff(h)) => ("handoff", client::handoff(h, deadline)),
            Err(refuse) => ("invalid", plain(refuse.reply())),
        }
    }

    fn result_name(reply: &HostToExt) -> &'static str {
        match reply {
            HostToExt::Pong {
                app: AppPresence::Running,
                ..
            } => "running",
            HostToExt::Pong { .. } => "notRunning",
            HostToExt::Accepted { .. } => "accepted",
            HostToExt::Refused { reason, .. } => client::reason_name(*reason),
        }
    }
}

/// Runs blocking I/O on a worker thread and gives up after `limit`; the process exits right after
/// its one reply, so an abandoned worker never outlives it.
#[cfg(windows)]
fn with_deadline<T: Send + 'static>(
    limit: std::time::Duration,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // The receiver is gone after a timeout; nothing left to report to.
        let _ = tx.send(work());
    });
    rx.recv_timeout(limit).ok().flatten()
}
