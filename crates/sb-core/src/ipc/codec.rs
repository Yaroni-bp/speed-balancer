//! Framing: `u32` LE length (1..=65536) + one UTF-8 JSON message.

use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{AppMsg, HelperMsg, IpcError, PROTOCOL, validate_channel_bytes};

/// Largest payload of one frame, in bytes.
pub const MAX_FRAME: usize = 65_536;
const HEADER: usize = 4;
/// Most bytes a decoder holds: one partial frame plus one chunk of at most a whole frame.
/// A caller that drains with `feed(&[])` before reading more never reaches it.
pub const MAX_BUFFERED: usize = 2 * (HEADER + MAX_FRAME);

/// Serializes one message into a complete frame.
pub fn encode<M: Serialize>(msg: &M) -> Result<Vec<u8>, IpcError> {
    let body = serde_json::to_vec(msg).map_err(|_| IpcError::Schema)?;
    let len = check_len(u32::try_from(body.len()).unwrap_or(u32::MAX))?;
    let mut frame = Vec::with_capacity(HEADER + body.len());
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

fn check_len(len: u32) -> Result<u32, IpcError> {
    if len == 0 || len as usize > MAX_FRAME {
        return Err(IpcError::FrameLength(len));
    }
    Ok(len)
}

/// Incremental frame reader. After any error it stays failed; the caller drops the stream.
pub struct Decoder<M> {
    buf: Vec<u8>,
    failed: Option<IpcError>,
    _msg: PhantomData<M>,
}

impl<M> Default for Decoder<M> {
    fn default() -> Self {
        Self {
            buf: Vec::new(),
            failed: None,
            _msg: PhantomData,
        }
    }
}

impl<M: DeserializeOwned + Checked> Decoder<M> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `bytes` and returns the next complete message, if any.
    /// Call again with `&[]` until `None` before feeding more; holding over [`MAX_BUFFERED`] bytes fails.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Option<M>, IpcError> {
        if let Some(err) = &self.failed {
            return Err(err.clone());
        }
        let result = if self.buf.len() + bytes.len() > MAX_BUFFERED {
            Err(IpcError::Overflow)
        } else {
            self.buf.extend_from_slice(bytes);
            self.next_frame()
        };
        if let Err(err) = &result {
            self.failed = Some(err.clone());
            self.buf = Vec::new();
        }
        result
    }

    fn next_frame(&mut self) -> Result<Option<M>, IpcError> {
        let Some(header) = self.buf.first_chunk::<HEADER>() else {
            return Ok(None);
        };
        // The length is checked before the body is buffered, so a huge header never allocates.
        let len = check_len(u32::from_le_bytes(*header))? as usize;
        if self.buf.len() < HEADER + len {
            return Ok(None);
        }
        let msg = parse_body::<M>(&self.buf[HEADER..HEADER + len])?;
        self.buf.drain(..HEADER + len);
        Ok(Some(msg))
    }
}

fn parse_body<M: DeserializeOwned + Checked>(body: &[u8]) -> Result<M, IpcError> {
    let text = std::str::from_utf8(body).map_err(|_| IpcError::Utf8)?;
    let msg: M = serde_json::from_str(text).map_err(|_| IpcError::Schema)?;
    msg.check()?;
    Ok(msg)
}

/// Checks serde cannot express; a failure is a decode error (the peer is dropped).
pub trait Checked {
    fn check(&self) -> Result<(), IpcError>;
}

impl Checked for AppMsg {
    fn check(&self) -> Result<(), IpcError> {
        match self {
            Self::Hello { protocol, .. } if *protocol != PROTOCOL => Err(IpcError::Protocol),
            _ => Ok(()),
        }
    }
}

/// A `helloOk` with another protocol still decodes: the app's handshake refuses it as
/// `helper_failed` reason `protocol`, not as a lost helper.
impl Checked for HelperMsg {
    fn check(&self) -> Result<(), IpcError> {
        match self {
            Self::Pong { channel_bytes, .. } => validate_channel_bytes(channel_bytes),
            _ => Ok(()),
        }
    }
}
