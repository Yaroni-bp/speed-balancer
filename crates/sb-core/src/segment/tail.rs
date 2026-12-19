//! Work for an idle stream once the queue is empty: split the largest remainder or hedge the tail.

use std::ops::Range;

use super::{Planner, Work, WorkId, WorkKind};
use crate::api::ChannelId;

fn overlap(a: &Range<u64>, b: &Range<u64>) -> bool {
    a.start < b.end && b.start < a.end
}

impl Planner {
    /// For an idle stream: queued work if any; else the back half of the largest remainder when it
    /// is at least 2 × min segment; else a hedge of the largest unraced tail, another channel's first.
    pub fn split_or_hedge(&mut self, channel: &ChannelId) -> Option<Work> {
        if let Some(work) = self.next(channel) {
            return Some(work);
        }
        if let Some(work) = self.split(channel) {
            return Some(work);
        }
        self.hedge(channel)
    }

    fn split(&mut self, channel: &ChannelId) -> Option<Work> {
        let (id, _, left) = self.unraced().max_by_key(|(_, _, r)| r.end - r.start)?;
        if left.end - left.start < self.min_segment.saturating_mul(2) {
            return None;
        }
        let mid = left.start + (left.end - left.start) / 2;
        self.active.get_mut(&id)?.end = mid;
        Some(self.start(channel, WorkKind::Split, mid..left.end))
    }

    /// The holder's channel may be what is slow, so another channel's tail is preferred; the own
    /// channel is the fallback so a single-channel download can still race its tail.
    fn hedge(&mut self, channel: &ChannelId) -> Option<Work> {
        let (_, _, left) = self
            .unraced()
            .filter(|(_, _, r)| !self.done.covers(r))
            .max_by_key(|(_, holder, r)| (*holder != channel, r.end - r.start))?;
        Some(self.start(channel, WorkKind::Hedge, left))
    }

    /// Attempts with bytes left that no other attempt is racing (with their channel); at most
    /// two attempts ever share a range.
    fn unraced(&self) -> impl Iterator<Item = (WorkId, &ChannelId, Range<u64>)> {
        self.active
            .iter()
            .filter(|(_, a)| a.cursor < a.end)
            .map(|(id, a)| (*id, &a.channel, a.remaining()))
            .filter(|(id, _, r)| {
                self.active
                    .iter()
                    .all(|(other, b)| other == id || !overlap(r, &b.remaining()))
            })
    }
}
