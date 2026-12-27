//! HTTP segment counts for the drawer, in units of the planner's segment size.

use std::collections::BTreeMap;

use sb_core::api::{ActivePart, ChannelId, ChannelSegments, SegmentCounts};
use sb_core::resume::save_done;
use sb_core::segment::longest_ranges;

use crate::engine::Engine;
use crate::http::SegmentSnapshot;

/// Parts sent per tick (tauri-ipc.ts `activeParts`).
const MAX_ACTIVE_PARTS: usize = 128;

/// `None` unless a ranged run of the item is going on right now.
pub(super) fn segments(engine: &Engine, id: &str) -> Option<SegmentCounts> {
    engine.http.segment_snapshot(id).map(|s| counts(&s))
}

fn channel<'a>(
    per: &'a mut BTreeMap<ChannelId, ChannelSegments>,
    id: &ChannelId,
) -> &'a mut ChannelSegments {
    per.entry(id.clone()).or_insert_with(|| ChannelSegments {
        id: id.clone(),
        done: 0,
        active: 0,
    })
}

/// Ascending by start; the stable sort keeps the older of two equal starts first.
fn active_parts(live: &[ActivePart]) -> Vec<ActivePart> {
    let mut parts = live.to_vec();
    parts.sort_by_key(|part| part.start);
    parts.truncate(MAX_ACTIVE_PARTS);
    parts
}

/// remaining =unassigned bytes per gap in segments, active = live streams, done = the rest of
/// the planned segments, so done + active + remaining is always the planner's work count.
fn counts(s: &SegmentSnapshot) -> SegmentCounts {
    let block = s.block.max(1);
    let mut covered = s.done.clone();
    let mut per = BTreeMap::new();
    for part in &s.live {
        covered.insert(part.pos..part.end);
        channel(&mut per, &part.channel_id).active += 1;
    }
    for (id, finished) in &s.finished {
        channel(&mut per, id).done += finished;
    }
    let remaining: u64 = covered
        .gaps(0..s.size)
        .iter()
        .map(|gap| (gap.end - gap.start).div_ceil(block))
        .sum();
    let active = s.live.len() as u64;
    SegmentCounts {
        done: s.size.div_ceil(block).saturating_sub(active + remaining),
        active,
        remaining,
        per_channel: per.into_values().collect(),
        done_ranges: longest_ranges(save_done(&s.done)),
        active_parts: active_parts(&s.live),
    }
}
