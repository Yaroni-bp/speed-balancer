//! Handoff pipe server (contracts/handoff-pipe.md): `\\.\pipe\speedbalancer-handoff-<SID>`, DACL = our
//! token's SID + SYSTEM, ≤ 4 instances. On connect the client's image + SID are checked before a byte
//! is read; then one request, one reply. The engine re-validates the message and never fetches anything.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use sb_core::handoff::peer::{HOST_EXE, pipe_name};
use sb_core::handoff::{AppRefuseReason, AppReply, HostMsg};
use sb_core::ipc::{Decoder, IpcError, encode};
use sb_engine::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use winnet::frames::{FrameReadError, read_frame};
use winnet::pipe_security::{client_pid, create_server_instance};
use winnet::process::PeerRule;

const MAX_INSTANCES: usize = 4;
/// The host writes its one frame right after connecting (handoff-pipe.md §Pipe timeouts).
const READ_DEADLINE: Duration = Duration::from_secs(1);
const REPLY_DEADLINE: Duration = Duration::from_secs(1);
/// After the reply: wait this long for the host to read it and close its end.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// Starts serving. A creation failure (name squatted, API error) is logged once; the integration
/// then stays "Not connected" until the next app start (no retry loop).
pub fn spawn(engine: Arc<Engine>) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = serve(engine).await {
            tracing::warn!(error = %e, "handoff pipe unavailable");
        }
    });
}

async fn serve(engine: Arc<Engine>) -> io::Result<()> {
    // Who we are and which client image we accept: our sibling host.
    let own = tokio::task::spawn_blocking(|| PeerRule::for_sibling(HOST_EXE))
        .await
        .map_err(io::Error::other)??;
    let own = Arc::new(own);
    let name = pipe_name(own.sid());
    // One permit per live instance (listening or being handled), so there are never more than 4.
    let slots = Arc::new(Semaphore::new(MAX_INSTANCES));
    let mut permit = acquire(&slots).await?;
    let mut server = create_server_instance(&name, own.sid(), true, MAX_INSTANCES)?;
    loop {
        if server.connect().await.is_err() {
            // The failed instance goes first, so its replacement never makes a fifth (R39).
            drop(server);
            server = create_server_instance(&name, own.sid(), false, MAX_INSTANCES)?;
            continue;
        }
        let next_permit = acquire(&slots).await?;
        let next = create_server_instance(&name, own.sid(), false, MAX_INSTANCES)?;
        let client = std::mem::replace(&mut server, next);
        let held = std::mem::replace(&mut permit, next_permit);
        tokio::spawn(handle(engine.clone(), own.clone(), client, held));
    }
}

async fn acquire(slots: &Arc<Semaphore>) -> io::Result<OwnedSemaphorePermit> {
    slots
        .clone()
        .acquire_owned()
        .await
        .map_err(io::Error::other)
}

/// One connection; dropping `pipe` disconnects the client, dropping `_slot` frees its instance.
async fn handle(
    engine: Arc<Engine>,
    own: Arc<PeerRule>,
    mut pipe: NamedPipeServer,
    _slot: OwnedSemaphorePermit,
) {
    if let Err(reason) = client_ok(&pipe, own).await {
        tracing::warn!(reason, "handoff pipe client rejected");
        return;
    }
    let reply = match tokio::time::timeout(READ_DEADLINE, read_msg(&mut pipe)).await {
        Ok(Ok(msg)) => engine.handoff_message(&msg),
        Ok(Err(ReadEnd::Invalid)) => AppReply::Refused {
            id: None,
            reason: AppRefuseReason::Invalid,
        },
        Ok(Err(ReadEnd::Drop)) | Err(_) => return,
    };
    let Ok(frame) = encode(&reply) else {
        return;
    };
    let sent = tokio::time::timeout(REPLY_DEADLINE, pipe.write_all(&frame)).await;
    if matches!(sent, Ok(Ok(()))) {
        // Closing our end first could discard the reply before the host reads it.
        let mut byte = [0u8; 1];
        let _ = tokio::time::timeout(CLOSE_WAIT, pipe.read(&mut byte)).await;
    }
}

/// `sb-nmhost.exe` in our own install dir, running as our user. Any failed call is a mismatch;
/// the error is a fixed reason for the log (R40).
async fn client_ok(pipe: &NamedPipeServer, own: Arc<PeerRule>) -> Result<(), &'static str> {
    let pid = client_pid(pipe).map_err(|_| "pid")?;
    let checked = tokio::task::spawn_blocking(move || own.check(pid)).await;
    match checked {
        Ok(Ok(())) => Ok(()),
        Ok(Err(reject)) => Err(reject.as_str()),
        Err(_) => Err("query"),
    }
}

/// Why no message came out of a connection.
enum ReadEnd {
    /// A whole frame that fails the schema or a field rule: `refused/invalid`.
    Invalid,
    /// Bad length, bad UTF-8, I/O error or early close: disconnect without a reply.
    Drop,
}

/// One frame, decoded and schema-checked (`HostMsg: Checked` runs the validator too).
async fn read_msg(pipe: &mut NamedPipeServer) -> Result<HostMsg, ReadEnd> {
    let mut decoder = Decoder::<HostMsg>::new();
    read_frame(pipe, |bytes| decoder.feed(bytes))
        .await
        .map_err(|e| match e {
            FrameReadError::Frame(IpcError::Schema) => ReadEnd::Invalid,
            _ => ReadEnd::Drop,
        })
}
