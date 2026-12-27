//! HTTP work planner: pull queue, split, hedge, reassign.
//!
//! Streams pull work, so a faster channel simply asks more often and takes more. The queue is never
//! stored: it is `[0, size)` minus done bytes minus what active attempts still have to fetch, so a
//! byte can never be lost or handed out twice as primary work.

mod tail;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Range;

use crate::api::{ActivePart, ByteRange, ChannelId};
use crate::ranges::RangeSet;

/// Planned blocks per file; enough that every stream of several channels gets more than one.
const TARGET_BLOCKS: u64 = 64;
/// Largest block: a slow stream holds at most this much of the tail before a split or hedge.
const MAX_BLOCK_BYTES: u64 = 8 * 1024 * 1024;
/// Done ranges sent to the UI (tauri-ipc.ts `doneRanges`).
const MAX_SENT_RANGES: usize = 256;

pub type WorkId = u64;

/// Ascending `ranges` cut to the longest ones, so missing bytes never look finished.
pub fn longest_ranges(mut ranges: Vec<ByteRange>) -> Vec<ByteRange> {
    if ranges.len() > MAX_SENT_RANGES {
        ranges.sort_unstable_by_key(|&[start, end]| (Reverse(end.saturating_sub(start)), start));
        ranges.truncate(MAX_SENT_RANGES);
        ranges.sort_unstable();
    }
    ranges
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkKind {
    /// A range nobody else is fetching, taken from the queue.
    Primary,
    /// The back half of another attempt's remainder; that attempt now stops where this one starts.
    Split,
    /// A second attempt at another channel's tail; the first to finish wins.
    Hedge,
}

/// One ranged request: fetch `range` on `channel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub id: WorkId,
    pub channel: ChannelId,
    pub kind: WorkKind,
    pub range: Range<u64>,
}

/// What a stream does after reporting bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Continue,
    /// Its range is complete (by itself, a split or a faster hedge) or it was withdrawn.
    Stop,
}

#[derive(Debug, Clone)]
struct Attempt {
    channel: ChannelId,
    start: u64,
    /// Next byte this stream will receive; it fetches sequentially.
    cursor: u64,
    /// Exclusive; lowered when the back half is split off.
    end: u64,
}

impl Attempt {
    fn remaining(&self) -> Range<u64> {
        self.cursor..self.end
    }
}

#[derive(Debug, Clone)]
pub struct Planner {
    size: u64,
    min_segment: u64,
    block: u64,
    done: RangeSet,
    active: BTreeMap<WorkId, Attempt>,
    next_id: WorkId,
}

impl Planner {
    /// A fresh download of `size` bytes; no split leaves a part under `min_segment`.
    pub fn new(size: u64, min_segment: u64) -> Self {
        Self::resume(size, min_segment, RangeSet::new())
    }

    /// Continues from saved done ranges (bytes past `size` are dropped).
    pub fn resume(size: u64, min_segment: u64, mut done: RangeSet) -> Self {
        done.subtract(size..u64::MAX);
        let min_segment = min_segment.max(1);
        let block = (size / TARGET_BLOCKS).clamp(min_segment, MAX_BLOCK_BYTES.max(min_segment));
        Self {
            size,
            min_segment,
            block,
            done,
            active: BTreeMap::new(),
            next_id: 0,
        }
    }

    /// The next queued range (at most one block) for a stream on `channel`.
    pub fn next(&mut self, channel: &ChannelId) -> Option<Work> {
        let gap = self.unassigned().into_iter().next()?;
        let end = gap.end.min(gap.start.saturating_add(self.block));
        Some(self.start(channel, WorkKind::Primary, gap.start..end))
    }

    /// Records `bytes` received at the attempt's cursor. Bytes past its (possibly lowered) end are
    /// not counted; the caller should trim writes to `remaining` first, though identical bytes
    /// written twice are harmless.
    pub fn advance(&mut self, id: WorkId, bytes: u64) -> Step {
        let Some(attempt) = self.active.get_mut(&id) else {
            return Step::Stop;
        };
        let take = bytes.min(attempt.end - attempt.cursor);
        self.done.insert(attempt.cursor..attempt.cursor + take);
        attempt.cursor += take;
        let left = attempt.remaining();
        if self.done.covers(&left) {
            Step::Stop
        } else {
            Step::Continue
        }
    }

    /// What the attempt still has to fetch: `[cursor, end)`; None once it is gone.
    pub fn remaining(&self, id: WorkId) -> Option<Range<u64>> {
        self.active.get(&id).map(Attempt::remaining)
    }

    /// The attempt as the drawer shows it; None once it is gone.
    pub fn part(&self, id: WorkId) -> Option<ActivePart> {
        self.active.get(&id).map(|a| ActivePart {
            channel_id: a.channel.clone(),
            start: a.start,
            pos: a.cursor,
            end: a.end,
        })
    }

    /// The attempt's stream ended. Anything it left unfetched returns to the queue. Returns the
    /// other attempts this made redundant (hedge losers); they are withdrawn and should be cancelled.
    pub fn complete(&mut self, id: WorkId) -> Vec<WorkId> {
        if self.active.remove(&id).is_none() {
            return Vec::new();
        }
        let losers: Vec<WorkId> = self
            .active
            .iter()
            .filter(|(_, a)| self.done.covers(&a.remaining()))
            .map(|(other, _)| *other)
            .collect();
        for loser in &losers {
            self.active.remove(loser);
        }
        losers
    }

    /// The attempt failed; its unfetched part returns to the queue unless a sibling still covers it.
    pub fn fail(&mut self, id: WorkId) {
        self.active.remove(&id);
    }

    /// Every in-flight attempt on `channel` is dropped; their unfetched ranges return to the queue.
    pub fn channel_down(&mut self, channel: &ChannelId) {
        self.active.retain(|_, a| &a.channel != channel);
    }

    /// Bytes received so far (what `doneRanges` persists).
    pub fn done(&self) -> &RangeSet {
        &self.done
    }

    /// Planned segment size (the drawer counts segments in these units).
    pub fn block(&self) -> u64 {
        self.block
    }

    pub fn is_finished(&self) -> bool {
        self.done.covers(&(0..self.size))
    }

    /// A stream asking now would get a queued range, not a split or hedge.
    pub fn has_queued(&self) -> bool {
        !self.unassigned().is_empty()
    }

    /// Ranges nobody has and nobody is fetching.
    fn unassigned(&self) -> Vec<Range<u64>> {
        let mut covered = self.done.clone();
        for a in self.active.values() {
            covered.insert(a.remaining());
        }
        covered.gaps(0..self.size)
    }

    fn start(&mut self, channel: &ChannelId, kind: WorkKind, range: Range<u64>) -> Work {
        let id = self.next_id;
        self.next_id += 1;
        let attempt = Attempt {
            channel: channel.clone(),
            start: range.start,
            cursor: range.start,
            end: range.end,
        };
        self.active.insert(id, attempt);
        Work {
            id,
            channel: channel.clone(),
            kind,
            range,
        }
    }
}
