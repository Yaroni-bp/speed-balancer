//! The one frame-read loop of every async pipe end: helper pipe (both sides) and handoff pipe server.

use std::io;

use sb_core::ipc::IpcError;
use tokio::io::{AsyncRead, AsyncReadExt};

const READ_CHUNK: usize = 8 * 1024;

/// Why no frame came out of the pipe.
#[derive(Debug, thiserror::Error)]
pub enum FrameReadError {
    #[error("pipe closed")]
    Closed,
    #[error("pipe read failed: {0}")]
    Io(#[source] io::Error),
    #[error("invalid frame: {0}")]
    Frame(#[source] IpcError),
}

/// Next message from `feed` (a `Decoder::feed`): buffered frames are drained before more is read, so
/// the decoder bound holds. Cancel-safe: read bytes reach `feed` before the next await.
pub async fn read_frame<M, R>(
    reader: &mut R,
    mut feed: impl FnMut(&[u8]) -> Result<Option<M>, IpcError>,
) -> Result<M, FrameReadError>
where
    R: AsyncRead + Unpin,
{
    let mut chunk = [0u8; READ_CHUNK];
    let mut fresh: &[u8] = &[];
    loop {
        if let Some(msg) = feed(fresh).map_err(FrameReadError::Frame)? {
            return Ok(msg);
        }
        let n = reader.read(&mut chunk).await.map_err(FrameReadError::Io)?;
        if n == 0 {
            return Err(FrameReadError::Closed);
        }
        fresh = &chunk[..n];
    }
}
