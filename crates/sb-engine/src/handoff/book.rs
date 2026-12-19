//! Offer queue (handoff-pipe.md §App handling): rate window, ≤ 20 pending offers with their ctx,
//! and the single-use tombstones of ended ids. Pure state; times are passed in.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sb_core::api::{HandoffId, HandoffKind, HandoffOffer};
use sb_core::handoff::{AppRefuseReason, PipeHandoff, RateWindow, site_host, source_browser};
use sb_core::input::{SourceUrl, parse_url};

use super::ctx::HandoffCtx;

/// FR-049: at most 10 accepted in any 60 s.
const RATE_MAX: usize = 10;
const RATE_WINDOW: Duration = Duration::from_secs(60);
/// More pending offers than this → `queueFull`.
const MAX_PENDING: usize = 20;
/// An unanswered offer and its ctx live this long; an ended id stays tombstoned this long.
pub(crate) const OFFER_TTL: Duration = Duration::from_secs(30 * 60);

struct Pending {
    offer: HandoffOffer,
    ctx: Option<Arc<HandoffCtx>>,
    at: Instant,
}

/// What one handoff did to the queue.
pub(crate) enum Admit {
    /// New offer: emit `app:handoff` and show the window.
    New(HandoffOffer),
    /// Pending or ended id: `accepted` again, nothing changes (the first message wins).
    Known,
    Refused(AppRefuseReason),
}

pub(crate) struct Book {
    rate: RateWindow,
    /// Oldest first.
    pending: Vec<Pending>,
    /// Ended ids and when they ended; evicted by age only.
    ended: HashMap<HandoffId, Instant>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            rate: RateWindow::new(RATE_MAX, RATE_WINDOW),
            pending: Vec::new(),
            ended: HashMap::new(),
        }
    }
}

impl Book {
    /// Known id first (before queue and rate), so a repeat never costs a slot.
    pub(crate) fn admit(&mut self, h: &PipeHandoff, now: Instant, now_ms: i64) -> Admit {
        self.evict_ended(now);
        if self.is_known(&h.id) {
            return Admit::Known;
        }
        if self.pending.len() >= MAX_PENDING {
            return Admit::Refused(AppRefuseReason::QueueFull);
        }
        if !self.rate.admit(now) {
            return Admit::Refused(AppRefuseReason::RateLimited);
        }
        let offer = offer_of(h, now_ms);
        let ctx = HandoffCtx::from_handoff(h).map(Arc::new);
        self.pending.push(Pending {
            offer: offer.clone(),
            ctx,
            at: now,
        });
        Admit::New(offer)
    }

    fn is_known(&self, id: &str) -> bool {
        self.ended.contains_key(id) || self.pending.iter().any(|p| p.offer.id == id)
    }

    /// Pending offers, oldest first (`Bootstrap.handoffs`).
    pub(crate) fn offers(&self) -> Vec<HandoffOffer> {
        self.pending.iter().map(|p| p.offer.clone()).collect()
    }

    /// The pending offer's URL and ctx; `None` once it ended.
    pub(crate) fn lookup(&self, id: &str) -> Option<(&str, Option<Arc<HandoffCtx>>)> {
        self.pending
            .iter()
            .find(|p| p.offer.id == id)
            .map(|p| (p.offer.url.as_str(), p.ctx.clone()))
    }

    /// Ends a pending offer (consumed or discarded): drops it and its ctx, tombstones the id.
    pub(crate) fn end(&mut self, id: &str, now: Instant) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.offer.id != id);
        let ended = self.pending.len() != before;
        if ended {
            self.ended.insert(id.to_owned(), now);
        }
        ended
    }

    /// Ends every offer older than the TTL; returns their ids.
    pub(crate) fn expire(&mut self, now: Instant) -> Vec<HandoffId> {
        self.evict_ended(now);
        let old: Vec<HandoffId> = self
            .pending
            .iter()
            .filter(|p| now.saturating_duration_since(p.at) >= OFFER_TTL)
            .map(|p| p.offer.id.clone())
            .collect();
        for id in &old {
            self.end(id, now);
        }
        old
    }

    fn evict_ended(&mut self, now: Instant) {
        self.ended
            .retain(|_, at| now.saturating_duration_since(*at) < OFFER_TTL);
    }

    /// Quit: every offer and ctx goes.
    pub(crate) fn clear(&mut self) {
        self.pending.clear();
    }
}

/// The UI's view: no cookies, referrer or UA; only the derived browser and referrer host.
fn offer_of(h: &PipeHandoff, now_ms: i64) -> HandoffOffer {
    let kind = match parse_url(&h.url) {
        Ok(SourceUrl::Magnet(_)) => HandoffKind::Magnet,
        _ => HandoffKind::Url,
    };
    HandoffOffer {
        id: h.id.clone(),
        kind,
        url: h.url.clone(),
        file_name: h.file_name.clone(),
        size_bytes: h.size_bytes,
        received_at: now_ms,
        source_browser: source_browser(h.user_agent.as_deref()),
        site_host: site_host(h.referrer.as_deref()),
    }
}
