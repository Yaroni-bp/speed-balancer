//! `stats_history` from the book (ARCHITECTURE §16.5 "history() rules"): zero-filled buckets oldest
//! first, channel order and colour, totals, wire values clamped to 2^53 − 1.

use std::collections::BTreeMap;

use super::date::{format_month, month_index};
use super::{ChannelUsage, UsageBook};
use crate::api::{ChannelId, StatsRange, UsageBucket, UsageChannel, UsageHistory, UsageValue};
use crate::caps::MAX_UI_BYTES;
use crate::schedule::{LocalDate, format_date};

/// Colour slots of the Channels page (`src/shared/lib/channel-color.ts`).
const COLOR_SLOTS: usize = 8;

/// A channel of the registry's current list that is connected now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChannel {
    pub id: ChannelId,
    pub name: String,
    pub color_index: u8,
}

/// What the engine knows now: connected channels in list order and the channels.json colour slots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Live {
    pub channels: Vec<LiveChannel>,
    pub slots: BTreeMap<ChannelId, u8>,
}

#[derive(Debug, Clone, Copy)]
enum Span {
    Days,
    Months,
}

/// The range's buckets as consecutive day or month numbers `first .. first + len`.
struct Layout {
    span: Span,
    first: i64,
    len: usize,
}

impl Layout {
    fn new(range: StatsRange, today: LocalDate) -> Self {
        let (span, len, last) = match range {
            StatsRange::Days7 => (Span::Days, 7, today.to_days()),
            StatsRange::Days30 => (Span::Days, 30, today.to_days()),
            StatsRange::Months12 => (Span::Months, 12, month_index(today)),
        };
        Self {
            span,
            first: last - (len as i64 - 1),
            len,
        }
    }

    fn start(&self, offset: usize) -> String {
        let n = self.first + offset as i64;
        match self.span {
            Span::Days => format_date(LocalDate::from_days(n)),
            Span::Months => format_month(n),
        }
    }

    fn slot(&self, date: LocalDate) -> Option<usize> {
        let n = match self.span {
            Span::Days => date.to_days(),
            Span::Months => month_index(date),
        };
        usize::try_from(n - self.first)
            .ok()
            .filter(|&i| i < self.len)
    }

    /// Per-bucket sums of one record; dates after `today` are never counted.
    fn sums(&self, record: &ChannelUsage, today: LocalDate) -> Vec<(u64, u64)> {
        let mut sums = vec![(0, 0); self.len];
        for (date, &(down, up)) in record.days.range(..=today) {
            if let Some(i) = self.slot(*date) {
                sums[i] = add(sums[i], (down, up));
            }
        }
        sums
    }
}

fn add(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

fn wire(id: &ChannelId, (down, up): (u64, u64)) -> UsageValue {
    UsageValue {
        id: id.clone(),
        down_bytes: down.min(MAX_UI_BYTES),
        up_bytes: up.min(MAX_UI_BYTES),
    }
}

impl UsageBook {
    /// The `range` view on `today`; empty book (or only zeros) → no channels, buckets with no values.
    pub fn history(&self, range: StatsRange, today: LocalDate, live: &Live) -> UsageHistory {
        let layout = Layout::new(range, today);
        let channels = self.listed(live);
        let mut buckets: Vec<UsageBucket> = (0..layout.len)
            .map(|i| UsageBucket {
                start: layout.start(i),
                values: Vec::with_capacity(channels.len()),
            })
            .collect();
        let mut totals = Vec::with_capacity(channels.len());
        for channel in &channels {
            let sums = self
                .channels
                .get(&channel.id)
                .map_or_else(|| vec![(0, 0); layout.len], |r| layout.sums(r, today));
            for (bucket, sum) in buckets.iter_mut().zip(&sums) {
                bucket.values.push(wire(&channel.id, *sum));
            }
            totals.push(wire(&channel.id, sums.iter().copied().fold((0, 0), add)));
        }
        UsageHistory {
            range,
            channels,
            buckets,
            totals,
        }
    }

    /// Records with stored bytes: connected ones in list order, then the rest by name, then id.
    fn listed(&self, live: &Live) -> Vec<UsageChannel> {
        let has_bytes = |id: &str| self.channels.get(id).is_some_and(ChannelUsage::has_bytes);
        let mut listed: Vec<UsageChannel> = live
            .channels
            .iter()
            .filter(|c| has_bytes(&c.id))
            .map(|c| UsageChannel {
                id: c.id.clone(),
                name: c.name.clone(),
                connected: true,
                color_index: c.color_index,
            })
            .collect();
        let mut others: Vec<(&ChannelId, &ChannelUsage)> = self
            .channels
            .iter()
            .filter(|(id, r)| r.has_bytes() && !live.channels.iter().any(|c| &c.id == *id))
            .collect();
        others.sort_by_cached_key(|(id, r)| (r.last_name.to_ascii_lowercase(), (*id).clone()));
        for (id, record) in others {
            let position = listed.len();
            listed.push(disconnected(id, record, live, position));
        }
        listed
    }
}

/// Last stored name (the id when none was ever seen); colour from channels.json, else by position.
fn disconnected(
    id: &ChannelId,
    record: &ChannelUsage,
    live: &Live,
    position: usize,
) -> UsageChannel {
    let name = if record.last_name.is_empty() {
        id.clone()
    } else {
        record.last_name.clone()
    };
    // position % 8 is below 8, so it fits u8.
    let fallback = (position % COLOR_SLOTS) as u8;
    UsageChannel {
        id: id.clone(),
        name,
        connected: false,
        color_index: live.slots.get(id).copied().unwrap_or(fallback),
    }
}
