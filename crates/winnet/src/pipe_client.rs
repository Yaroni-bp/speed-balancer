//! App end of the helper pipe (contracts/helper-pipe.md): connect, verify the server, then frames
//! via `sb_core::ipc`. Async and non-blocking: use it directly on the tokio runtime.

use std::io;
use std::time::Duration;

use sb_core::api::{AppError, ErrorCode};
use sb_core::ipc::{AppMsg, Decoder, HelperMsg, IpcError, encode};
use tokio::io::AsyncWriteExt;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::time::Instant;

use crate::elevate::{ChildHandle, RunArgs, exit_error};
use crate::frames::{FrameReadError, read_frame};
use crate::pipe_security::{OpenFailure, server_process_id};

/// Longer than the helper's own 15 s client wait, because it restores leftovers before listening.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_DELAY: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub enum PipeError {
    /// The helper exited before the pipe was connected (code per helper-pipe.md).
    #[error("helper exited with code {0}")]
    HelperExited(u32),
    #[error("helper pipe did not appear in time")]
    Timeout,
    /// The pipe's server is not the helper we launched; the pipe was closed unused.
    #[error("pipe server is not the launched helper")]
    ServerMismatch,
    #[error("opening the helper pipe failed: {0}")]
    Open(#[source] io::Error),
    #[error("helper pipe I/O failed: {0}")]
    Io(#[source] io::Error),
    #[error("helper sent an invalid frame: {0}")]
    Protocol(#[source] IpcError),
    #[error("helper closed the pipe")]
    Closed,
}

/// Connect-phase errors become `helper_failed`/`driver_failed`; a broken session becomes `helper_lost`.
impl From<PipeError> for AppError {
    fn from(err: PipeError) -> Self {
        let failed = |reason: &str| Self::new(ErrorCode::HelperFailed).with_param("reason", reason);
        match err {
            PipeError::HelperExited(code) => exit_error(code),
            PipeError::Timeout => failed("timeout"),
            PipeError::ServerMismatch => failed("server_mismatch"),
            PipeError::Open(_) => failed("pipe_open"),
            PipeError::Io(_) | PipeError::Protocol(_) | PipeError::Closed => {
                Self::new(ErrorCode::HelperLost)
            }
        }
    }
}

/// A pipe whose server process was verified to be the launched helper.
pub struct PipeConn {
    pipe: NamedPipeClient,
    decoder: Decoder<HelperMsg>,
}

/// Opens `args`' pipe (retrying while the helper starts) and checks that its server PID equals
/// `child`'s before anything is sent. Mismatch → the pipe is closed, [`PipeError::ServerMismatch`].
pub async fn connect(args: &RunArgs, child: &ChildHandle) -> Result<PipeConn, PipeError> {
    let pipe = open_with_retry(args.pipe_name(), child).await?;
    verify_server(&pipe, child.pid())?;
    Ok(PipeConn {
        pipe,
        decoder: Decoder::new(),
    })
}

async fn open_with_retry(name: &str, child: &ChildHandle) -> Result<NamedPipeClient, PipeError> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        // tokio's default SECURITY_IDENTIFICATION QoS stops the server from impersonating us.
        match ClientOptions::new().open(name) {
            Ok(pipe) => return Ok(pipe),
            Err(e) if is_not_ready(&e) => {}
            Err(e) => return Err(PipeError::Open(e)),
        }
        if let Some(code) = child.exit_code().map_err(PipeError::Open)? {
            return Err(PipeError::HelperExited(code));
        }
        if Instant::now() >= deadline {
            return Err(PipeError::Timeout);
        }
        tokio::time::sleep(RETRY_DELAY).await;
    }
}

fn is_not_ready(err: &io::Error) -> bool {
    matches!(
        OpenFailure::of(err),
        OpenFailure::NoPipe | OpenFailure::Busy
    )
}

fn verify_server(pipe: &NamedPipeClient, expected: u32) -> Result<(), PipeError> {
    let pid = server_process_id(pipe).map_err(PipeError::Open)?;
    if pid != expected {
        tracing::warn!(
            pid,
            expected,
            "helper pipe rejected: server is another process"
        );
        return Err(PipeError::ServerMismatch);
    }
    Ok(())
}

impl PipeConn {
    /// Writes one frame. Not cancel-safe: do not race it in `select!`.
    pub async fn send(&mut self, msg: &AppMsg) -> Result<(), PipeError> {
        let frame = encode(msg).map_err(PipeError::Protocol)?;
        self.pipe.write_all(&frame).await.map_err(PipeError::Io)
    }

    /// Next helper message. Cancel-safe (bytes already read stay buffered), so it can share a
    /// `select!` with the 2 s ping timer. Any invalid frame ends the stream.
    pub async fn recv(&mut self) -> Result<HelperMsg, PipeError> {
        let decoder = &mut self.decoder;
        read_frame(&mut self.pipe, |bytes| decoder.feed(bytes))
            .await
            .map_err(|e| match e {
                FrameReadError::Closed => PipeError::Closed,
                FrameReadError::Io(e) => PipeError::Io(e),
                FrameReadError::Frame(e) => PipeError::Protocol(e),
            })
    }
}
