//! Helper pipe messages and frame codec (contracts/helper-pipe.md). Every byte from the pipe is untrusted.

mod codec;
pub mod exit;
mod msg;
#[cfg(test)]
mod protocol2_tests;
#[cfg(test)]
mod tests;
mod validate;

pub use codec::{Checked, Decoder, MAX_BUFFERED, MAX_FRAME, encode};
pub use msg::{
    AppMsg, ChannelBytes, ChannelSpec, HelperErrorCode, HelperMsg, HelperState, MAX_ERROR_DETAIL,
    PROTOCOL, Token,
};
pub use validate::{
    MAX_CHANNELS, MAX_EXCLUSIONS, MAX_WEIGHT, validate_channel_bytes, validate_exclusion_keys,
    validate_specs,
};

/// Why a frame or a channel set was refused. Never carries payload bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IpcError {
    #[error("frame length {0} outside 1..=65536")]
    FrameLength(u32),
    #[error("frame is not valid UTF-8")]
    Utf8,
    #[error("frame does not match the message schema")]
    Schema,
    #[error("unsupported protocol version")]
    Protocol,
    #[error("peer sent more than the decoder may buffer")]
    Overflow,
    #[error("invalid channel set: {0}")]
    InvalidChannels(&'static str),
    #[error("invalid exclusion set: {0}")]
    InvalidExclusions(&'static str),
    #[error("invalid channel byte counts: {0}")]
    ChannelBytes(&'static str),
}
