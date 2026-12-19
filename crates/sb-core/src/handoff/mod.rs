//! Browser handoff (L01): native-messaging and handoff-pipe message types, shared by `sb-nmhost` and the app.

mod frame;
mod msg;
pub mod origins;
pub mod peer;
mod rate;
pub mod referer;
pub mod source;
#[cfg(test)]
mod tests;
mod validate;

pub use frame::{FrameError, parse_request, read_frame, write_frame};
pub use msg::{
    AppPresence, AppRefuseReason, AppReply, ExtHandoff, ExtToHost, HandoffVia, HostMsg, HostToExt,
    NM_PROTOCOL, PipeHandoff, RefuseReason, V1,
};
pub use origins::origin_from_argv;
pub use rate::RateWindow;
pub use referer::{referer_for, same_origin};
pub use source::{site_host, source_browser};
pub use validate::{
    MAX_COOKIES_BYTES, MAX_FILE_NAME_CHARS, MAX_REFERRER_BYTES, MAX_SIZE_BYTES,
    MAX_USER_AGENT_BYTES, Refuse, Validated, is_uuid_v4, validate, validate_pipe,
};
