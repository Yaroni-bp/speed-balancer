//! HTTP segment counts for the drawer, in units of the planner's segment size.

use std::collections::BTreeMap;

use sb_core::api::{ChannelId, ChannelSegments, SegmentCounts};

use crate::engine::Engine;
use crate::http::SegmentSnapshot;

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

/// remaining =unassigned bytes per gap in segments, active = live streams, done = the rest of
/// the planned segments, so done + active + remaining is always the planner's work count.
fn counts(s: &SegmentSnapshot) -> SegmentCounts {
    let block = s.block.max(1);
    let mut covered = s.done.clone();
    let mut per = BTreeMap::new();
    for (id, left) in &s.live {
        covered.insert(left.clone());
        channel(&mut per, id).active += 1;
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
    }
}
