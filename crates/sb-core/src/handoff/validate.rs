//! Field limits of contracts/native-messaging.md §Validation. One rule set for the host (stdio) and
//! the app (pipe re-validation); a failure never says which field or echoes a byte of it.

use url::Url;

use super::msg::{ExtHandoff, ExtToHost, HostMsg, HostToExt, PipeHandoff, RefuseReason, V1};
use crate::input::{MAX_URL_BYTES, SourceUrl, parse_url};

pub const MAX_FILE_NAME_CHARS: usize = 1024;
/// 2^53: the largest integer a JS number holds exactly.
pub const MAX_SIZE_BYTES: u64 = 1 << 53;
pub const MAX_REFERRER_BYTES: usize = 8192;
pub const MAX_USER_AGENT_BYTES: usize = 512;
pub const MAX_COOKIES_BYTES: usize = 32_768;
const UUID_LEN: usize = 36;
const UUID_HYPHENS: [usize; 4] = [8, 13, 18, 23];
const UUID_VERSION_AT: usize = 14;
const UUID_VARIANT_AT: usize = 19;

/// Any failed rule: the reply is `refused/invalid` with `id: null`. Carries no payload on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refuse;

impl Refuse {
    /// The host's reply; it never echoes input, not even the id.
    pub fn reply(self) -> HostToExt {
        HostToExt::Refused {
            v: V1,
            id: None,
            reason: RefuseReason::Invalid,
        }
    }
}

/// A message that passed every rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Validated {
    Ping,
    Handoff(PipeHandoff),
}

impl Validated {
    /// The same message for the handoff pipe (handoff-pipe.md: the validated fields, no `v`).
    pub fn into_pipe_msg(self) -> HostMsg {
        match self {
            Self::Ping => HostMsg::Ping {},
            Self::Handoff(h) => HostMsg::Handoff(h),
        }
    }
}

/// Host side: a parsed extension message.
pub fn validate(msg: &ExtToHost) -> Result<Validated, Refuse> {
    match msg {
        ExtToHost::Ping { v: V1 } => Ok(Validated::Ping),
        ExtToHost::Handoff(h) => {
            let pipe = from_ext(h);
            check_handoff(&pipe)?;
            Ok(Validated::Handoff(pipe))
        }
    }
}

/// App side: the same rules again on what the host forwarded.
pub fn validate_pipe(msg: &HostMsg) -> Result<Validated, Refuse> {
    match msg {
        HostMsg::Ping {} => Ok(Validated::Ping),
        HostMsg::Handoff(h) => {
            check_handoff(h)?;
            Ok(Validated::Handoff(h.clone()))
        }
    }
}

fn from_ext(h: &ExtHandoff) -> PipeHandoff {
    PipeHandoff {
        id: h.id.clone(),
        url: h.url.clone(),
        file_name: h.file_name.clone(),
        size_bytes: h.size_bytes,
        referrer: h.referrer.clone(),
        user_agent: h.user_agent.clone(),
        cookies: h.cookies.clone(),
        via: h.via,
    }
}

fn check_handoff(h: &PipeHandoff) -> Result<(), Refuse> {
    let web = check_url(&h.url)?;
    let ok = is_uuid_v4(&h.id)
        && h.file_name.as_deref().is_none_or(is_file_name)
        && h.size_bytes.is_none_or(|n| n <= MAX_SIZE_BYTES)
        && h.referrer.as_deref().is_none_or(is_referrer)
        && h.user_agent.as_deref().is_none_or(is_user_agent)
        && h.cookies.as_deref().is_none_or(|c| web && is_cookies(c));
    if ok { Ok(()) } else { Err(Refuse) }
}

/// `input` rules, plus nothing the URL parser would silently strip (tab/CR/LF, edge spaces):
/// the raw string is what gets forwarded, so it must be exactly what was checked.
fn check_url(raw: &str) -> Result<bool, Refuse> {
    if !is_clean(raw) {
        return Err(Refuse);
    }
    match parse_url(raw) {
        Ok(SourceUrl::Http(_)) => Ok(true),
        Ok(SourceUrl::Magnet(_)) => Ok(false),
        Err(_) => Err(Refuse),
    }
}

fn is_clean(raw: &str) -> bool {
    raw.len() <= MAX_URL_BYTES && raw.trim() == raw && !raw.chars().any(char::is_control)
}

/// Lowercase 8-4-4-4-12 hex with version 4 and the RFC 4122 variant (`crypto.randomUUID`).
pub fn is_uuid_v4(id: &str) -> bool {
    let b = id.as_bytes();
    let shape = b.len() == UUID_LEN
        && b.iter().enumerate().all(|(i, c)| {
            if UUID_HYPHENS.contains(&i) {
                *c == b'-'
            } else {
                c.is_ascii_digit() || (b'a'..=b'f').contains(c)
            }
        });
    shape && b[UUID_VERSION_AT] == b'4' && matches!(b[UUID_VARIANT_AT], b'8' | b'9' | b'a' | b'b')
}

/// Bidi controls let `report<U+202E>fdp.exe` render as `reportexe.pdf` in the confirm dialog.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_file_name(name: &str) -> bool {
    name.chars().count() <= MAX_FILE_NAME_CHARS
        && !name.chars().any(|c| c.is_control() || is_bidi_control(c))
}

fn is_referrer(raw: &str) -> bool {
    if raw.len() > MAX_REFERRER_BYTES || !is_clean(raw) || raw_authority(raw).contains('@') {
        return false;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

/// The text between the scheme and the path, as typed (the parser drops an empty `@`).
fn raw_authority(raw: &str) -> &str {
    let rest = raw.split_once(':').map_or(raw, |(_, rest)| rest);
    let rest = rest.trim_start_matches(['/', '\\']);
    rest.split(['/', '\\', '?', '#']).next().unwrap_or_default()
}

fn is_user_agent(ua: &str) -> bool {
    ua.len() <= MAX_USER_AGENT_BYTES && ua.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

/// Printable ASCII + TAB only: no CR/LF/NUL, so no header injection.
fn is_cookies(cookies: &str) -> bool {
    cookies.len() <= MAX_COOKIES_BYTES
        && cookies
            .bytes()
            .all(|b| b == b'\t' || (0x20..=0x7E).contains(&b))
}
