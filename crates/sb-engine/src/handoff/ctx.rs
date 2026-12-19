//! `HandoffCtx`: the browser's cookies, referrer and user agent for one handed URL (FR-051). Memory
//! only: no `Serialize`, a `Debug` that prints no value, dropped on completion/removal/discard/TTL/quit.

use std::fmt;

use hyper::header::HeaderValue;
use sb_core::handoff::PipeHandoff;
use url::Url;

/// Built once from a re-validated handoff. Header values go through `HeaderValue::from_str`; a value
/// that fails is dropped (the validator's CR/LF/NUL filter is only the first line of defence).
pub struct HandoffCtx {
    /// The handed URL: its origin is the only one that ever gets `Cookie`.
    pub(crate) handed: Url,
    pub(crate) cookie: Option<HeaderValue>,
    pub(crate) referrer: Option<Url>,
    pub(crate) user_agent: Option<HeaderValue>,
}

impl HandoffCtx {
    /// `None` for magnets and for handoffs that carry nothing to replay.
    pub(crate) fn from_handoff(h: &PipeHandoff) -> Option<Self> {
        let handed = Url::parse(&h.url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))?;
        let cookie = h.cookies.as_deref().and_then(sensitive_value);
        let referrer = h.referrer.as_deref().and_then(|r| Url::parse(r).ok());
        let user_agent = h
            .user_agent
            .as_deref()
            .and_then(|ua| HeaderValue::from_str(ua).ok());
        if cookie.is_none() && referrer.is_none() && user_agent.is_none() {
            return None;
        }
        Some(Self {
            handed,
            cookie,
            referrer,
            user_agent,
        })
    }
}

/// Marked sensitive so hyper's own `Debug` and HPACK never expose it either.
fn sensitive_value(raw: &str) -> Option<HeaderValue> {
    let mut value = HeaderValue::from_str(raw).ok()?;
    value.set_sensitive(true);
    Some(value)
}

/// Only which parts are present; never a value, not even the URL.
impl fmt::Debug for HandoffCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandoffCtx")
            .field("cookie", &self.cookie.is_some())
            .field("referrer", &self.referrer.is_some())
            .field("user_agent", &self.user_agent.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use sb_core::handoff::HandoffVia;

    use super::*;

    fn handoff(url: &str, cookies: Option<&str>) -> PipeHandoff {
        PipeHandoff {
            id: "3f2a1b0c-9d8e-4f7a-8b6c-5d4e3f2a1b0c".into(),
            url: url.into(),
            file_name: None,
            size_bytes: None,
            referrer: Some("https://ref.example/secret-path?q=1".into()),
            user_agent: Some("Mozilla/5.0 UniqueAgent/1.0".into()),
            cookies: cookies.map(str::to_owned),
            via: HandoffVia::Download,
        }
    }

    #[test]
    fn debug_prints_no_value() {
        let ctx = HandoffCtx::from_handoff(&handoff(
            "https://files.example/a.zip",
            Some("sid=cookie-secret-value"),
        ))
        .unwrap();
        let shown = format!("{ctx:?}");
        for secret in [
            "cookie-secret-value",
            "secret-path",
            "UniqueAgent",
            "files.example",
        ] {
            assert!(!shown.contains(secret), "Debug leaks {secret}: {shown}");
        }
    }

    #[test]
    fn bad_header_values_are_dropped_and_magnets_carry_none() {
        let ctx = HandoffCtx::from_handoff(&handoff("https://f.example/a", Some("a=1\r\nX: y")));
        let ctx = ctx.unwrap();
        assert!(ctx.cookie.is_none());
        assert!(ctx.user_agent.is_some() && ctx.referrer.is_some());
        let magnet = handoff(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            None,
        );
        assert!(HandoffCtx::from_handoff(&magnet).is_none());
    }
}
