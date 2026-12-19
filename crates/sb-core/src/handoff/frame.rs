//! Native-messaging stdio framing: `u32` native-endian length + UTF-8 JSON (native-messaging.md §Framing).

use std::io::{self, Read, Write};

use super::msg::{AppReply, ExtToHost, HostMsg, HostToExt};
use super::validate::{Refuse, validate_pipe};
use crate::ipc::{Checked, IpcError, MAX_FRAME};

const HEADER: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// 0 or over 65 536: refused before a single body byte is read.
    #[error("frame length {0} outside 1..=65536")]
    Length(u32),
    #[error("reading the frame failed: {0}")]
    Io(#[from] io::Error),
}

/// Reads one request body. The length is checked before any allocation, and the buffer is
/// exactly that long.
pub fn read_frame<R: Read>(input: &mut R) -> Result<Vec<u8>, FrameError> {
    let mut header = [0u8; HEADER];
    input.read_exact(&mut header)?;
    let len = u32::from_ne_bytes(header);
    if len == 0 || len as usize > MAX_FRAME {
        return Err(FrameError::Length(len));
    }
    let mut body = vec![0u8; len as usize];
    input.read_exact(&mut body)?;
    Ok(body)
}

/// UTF-8 + schema (`deny_unknown_fields`, `v == 1`, known `type`); field rules follow in `validate`.
pub fn parse_request(body: &[u8]) -> Result<ExtToHost, Refuse> {
    let text = std::str::from_utf8(body).map_err(|_| Refuse)?;
    serde_json::from_str(text).map_err(|_| Refuse)
}

/// Writes one reply frame and flushes it.
pub fn write_frame<W: Write>(out: &mut W, reply: &HostToExt) -> io::Result<()> {
    let body = serde_json::to_vec(reply).map_err(io::Error::other)?;
    let len = u32::try_from(body.len()).map_err(io::Error::other)?;
    out.write_all(&len.to_ne_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

/// The app re-validates every forwarded message while decoding it (handoff-pipe.md §App handling).
impl Checked for HostMsg {
    fn check(&self) -> Result<(), IpcError> {
        validate_pipe(self).map(drop).map_err(|_| IpcError::Schema)
    }
}

/// The host relays only the reply's type and reason, never its `id`, so nothing more to check.
impl Checked for AppReply {
    fn check(&self) -> Result<(), IpcError> {
        Ok(())
    }
}
