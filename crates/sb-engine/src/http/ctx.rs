//! `RequestCtx`: a handed item's browser context as it applies to one run (a probe chain, or a job
//! run with its segments). `Cookie` goes only to the handed URL's exact origin and, once a hop of the
//! run leaves that origin, never again in that run (SECURITY.md T034). Every run starts again at the
//! handed URL, so a resume's first hop gets it; the other origin never does.

use std::sync::Arc;

use hyper::header::{COOKIE, HeaderMap, HeaderValue, REFERER, USER_AGENT};
use sb_core::handoff::{referer_for, same_origin};
use url::Url;

use crate::handoff::HandoffCtx;

#[derive(Clone, Default)]
pub(crate) struct RequestCtx {
    ctx: Option<Arc<HandoffCtx>>,
    /// This run has not left the handed origin yet.
    cookie_ok: bool,
}

impl RequestCtx {
    /// A new run from the handed URL; `None` = plain requests (the app's own UA, nothing else).
    pub(crate) fn start(ctx: Option<Arc<HandoffCtx>>) -> Self {
        Self {
            ctx,
            cookie_ok: true,
        }
    }

    pub(crate) fn handoff(&self) -> Option<&Arc<HandoffCtx>> {
        self.ctx.as_ref()
    }

    /// A redirect hop: leaving the handed origin turns `Cookie` off for the rest of the run.
    pub(crate) fn follow(&mut self, target: &Url) {
        if let Some(ctx) = &self.ctx
            && !same_origin(&ctx.handed, target)
        {
            self.cookie_ok = false;
        }
    }

    /// Adds `Cookie` (exact origin, run still on it), `Referer` (strict-origin-when-cross-origin)
    /// and `User-Agent` for a request to `target`. Call `follow(target)` first.
    pub(crate) fn apply(&self, target: &Url, headers: &mut HeaderMap) {
        let Some(ctx) = &self.ctx else {
            return;
        };
        if let Some(cookie) = &ctx.cookie
            && self.cookie_ok
            && same_origin(&ctx.handed, target)
        {
            headers.insert(COOKIE, cookie.clone());
        }
        let referer = ctx.referrer.as_ref().and_then(|r| referer_for(r, target));
        if let Some(value) = referer.and_then(|r| HeaderValue::from_str(&r).ok()) {
            headers.insert(REFERER, value);
        }
        if let Some(ua) = &ctx.user_agent {
            headers.insert(USER_AGENT, ua.clone());
        }
    }
}
