//! Byte-interval set: sorted, merged, half-open `[start, end)` ranges over u64 offsets.

#[cfg(test)]
mod tests;

use std::ops::Range;

/// Disjoint, non-adjacent, non-empty ranges kept in ascending order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RangeSet {
    ranges: Vec<Range<u64>>,
}

impl RangeSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `r`, merging it with every range it overlaps or touches. Empty ranges are ignored.
    pub fn insert(&mut self, r: Range<u64>) {
        if r.is_empty() {
            return;
        }
        let lo = self.ranges.partition_point(|x| x.end < r.start);
        let hi = self.ranges.partition_point(|x| x.start <= r.end);
        if lo == hi {
            self.ranges.insert(lo, r);
            return;
        }
        let start = r.start.min(self.ranges[lo].start);
        let end = r.end.max(self.ranges[hi - 1].end);
        self.ranges.splice(lo..hi, std::iter::once(start..end));
    }

    /// Removes every byte of `r` from the set.
    pub fn subtract(&mut self, r: Range<u64>) {
        if r.is_empty() {
            return;
        }
        let lo = self.ranges.partition_point(|x| x.end <= r.start);
        let hi = self.ranges.partition_point(|x| x.start < r.end);
        if lo >= hi {
            return;
        }
        let left = self.ranges[lo].start..r.start;
        let right = r.end..self.ranges[hi - 1].end;
        let kept = [left, right].into_iter().filter(|x| !x.is_empty());
        self.ranges.splice(lo..hi, kept);
    }

    /// The parts of `within` that the set does not cover, in ascending order.
    pub fn gaps(&self, within: Range<u64>) -> Vec<Range<u64>> {
        let mut out = Vec::new();
        let mut cursor = within.start;
        let first = self.ranges.partition_point(|x| x.end <= within.start);
        for r in self.ranges[first..]
            .iter()
            .take_while(|x| x.start < within.end)
        {
            if r.start > cursor {
                out.push(cursor..r.start);
            }
            cursor = cursor.max(r.end);
        }
        if cursor < within.end {
            out.push(cursor..within.end);
        }
        out
    }

    /// True when every byte of `r` is in the set (always true for an empty `r`).
    pub fn covers(&self, r: &Range<u64>) -> bool {
        if r.is_empty() {
            return true;
        }
        let idx = self.ranges.partition_point(|x| x.end <= r.start);
        self.ranges
            .get(idx)
            .is_some_and(|x| x.start <= r.start && x.end >= r.end)
    }

    /// Number of bytes in the set.
    pub fn total(&self) -> u64 {
        self.ranges.iter().map(|r| r.end - r.start).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The ranges, ascending and merged.
    pub fn ranges(&self) -> &[Range<u64>] {
        &self.ranges
    }
}
