use std::collections::HashMap;

use super::*;

const KIB: u64 = 1024;
const GIB: u64 = 1 << 30;
const CHANNELS: [&str; 3] = ["a", "b", "c"];
const MAX_LIVE: usize = 9;
const RANDOM_STEPS: usize = 20_000;
const DRAIN_LIMIT: usize = 10_000;

fn ch(id: &str) -> ChannelId {
    id.to_owned()
}

fn disjoint(set: &RangeSet, r: &Range<u64>) -> bool {
    set.gaps(r.clone()) == vec![r.clone()]
}

/// The set is exactly `r`.
fn exactly(set: &RangeSet, r: Range<u64>) -> bool {
    set.covers(&r) && set.total() == r.end - r.start
}

/// xorshift64: deterministic randomness without a new dependency.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
}

/// A fake engine: streams that write (into `written`) what the planner hands out.
struct Sim {
    p: Planner,
    rng: Rng,
    written: Vec<bool>,
    live: HashMap<WorkId, Work>,
    /// Handed-out work per kind, to prove the run exercised splits and hedges.
    kinds: HashMap<String, usize>,
}

impl Sim {
    fn new(size: u64, seed: u64) -> Self {
        Self {
            p: Planner::new(size, 4 * KIB),
            rng: Rng(seed),
            written: vec![false; usize::try_from(size).unwrap()],
            live: HashMap::new(),
            kinds: HashMap::new(),
        }
    }

    fn take(&mut self, channel: &str, idle: bool) {
        let channel = ch(channel);
        let work = if idle {
            self.p.split_or_hedge(&channel)
        } else {
            self.p.next(&channel)
        };
        let Some(work) = work else { return };
        if work.kind == WorkKind::Primary {
            assert!(
                disjoint(self.p.done(), &work.range),
                "{work:?} refetches done bytes"
            );
        }
        if work.kind != WorkKind::Hedge {
            for other in self.live.keys() {
                let r = self.p.remaining(*other).unwrap();
                assert!(
                    work.range.end <= r.start || r.end <= work.range.start,
                    "overlap"
                );
            }
        }
        *self.kinds.entry(format!("{:?}", work.kind)).or_default() += 1;
        self.live.insert(work.id, work);
    }

    /// The stream receives up to `max` bytes, writes them, then reports them.
    fn receive(&mut self, id: WorkId, max: u64) {
        let r = self.p.remaining(id).unwrap();
        let n = max.min(r.end - r.start);
        let (from, to) = (
            usize::try_from(r.start).unwrap(),
            usize::try_from(r.start + n).unwrap(),
        );
        self.written[from..to].fill(true);
        if self.p.advance(id, n) == Step::Stop {
            self.end(id);
        }
    }

    fn end(&mut self, id: WorkId) {
        self.live.remove(&id);
        for loser in self.p.complete(id) {
            assert!(self.live.remove(&loser).is_some());
        }
    }

    fn random_live(&mut self) -> Option<WorkId> {
        let mut ids: Vec<WorkId> = self.live.keys().copied().collect();
        ids.sort_unstable();
        let len = u64::try_from(ids.len()).unwrap();
        (len > 0).then(|| ids[usize::try_from(self.rng.below(len)).unwrap()])
    }

    fn random_step(&mut self) {
        let roll = self.rng.below(100);
        let channel = CHANNELS[usize::try_from(self.rng.below(3)).unwrap()];
        if roll < 30 {
            if self.live.len() < MAX_LIVE {
                self.take(channel, roll < 25);
            }
            return;
        }
        let Some(id) = self.random_live() else { return };
        match roll {
            30..=89 => {
                let max = self.rng.below(8 * KIB);
                self.receive(id, max);
            }
            90..=94 => {
                self.live.remove(&id);
                self.p.fail(id);
            }
            95..=97 => self.end(id),
            _ => {
                self.live.retain(|_, w| w.channel != channel);
                self.p.channel_down(&ch(channel));
            }
        }
    }

    fn drain(&mut self) {
        for _ in 0..DRAIN_LIMIT {
            if self.p.is_finished() {
                return;
            }
            if self.live.is_empty() {
                self.take("a", true);
            }
            let id = self.random_live().unwrap();
            self.receive(id, u64::MAX);
        }
        panic!("planner did not finish");
    }
}

#[test]
fn random_run_ends_with_every_byte_once_and_no_gaps() {
    let size = 4096 * KIB + 13;
    let mut kinds: HashMap<String, usize> = HashMap::new();
    for seed in 1..=8_u64 {
        let mut sim = Sim::new(size, seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for _ in 0..RANDOM_STEPS {
            sim.random_step();
        }
        sim.drain();
        assert!(exactly(sim.p.done(), 0..size));
        assert_eq!(sim.p.done().total(), size);
        assert!(
            sim.written.iter().all(|w| *w),
            "seed {seed}: byte counted but never written"
        );
        assert_eq!(sim.p.next(&ch("b")), None);
        assert_eq!(sim.p.split_or_hedge(&ch("b")), None);
        for (kind, n) in sim.kinds {
            *kinds.entry(kind).or_default() += n;
        }
    }
    for kind in ["Primary", "Split", "Hedge"] {
        assert!(
            kinds.get(kind).is_some_and(|n| *n > 0),
            "no {kind}: {kinds:?}"
        );
    }
}

#[test]
fn channel_down_requeues_in_flight_remainder() {
    let mut p = Planner::new(64 * KIB, 16 * KIB);
    let w = p.next(&ch("a")).unwrap();
    assert_eq!(w.range, 0..16 * KIB);
    assert_eq!(p.advance(w.id, 4 * KIB), Step::Continue);
    let w2 = p.next(&ch("a")).unwrap();
    p.channel_down(&ch("a"));
    assert_eq!(p.advance(w2.id, 1), Step::Stop);
    let mut handed = RangeSet::new();
    while let Some(again) = p.next(&ch("b")) {
        assert!(disjoint(&handed, &again.range));
        handed.insert(again.range);
    }
    assert!(exactly(&handed, 4 * KIB..64 * KIB));
    assert!(exactly(p.done(), 0..4 * KIB));
}

#[test]
fn idle_stream_splits_at_exactly_twice_min_segment() {
    let mut p = one_block_planner(8 * KIB, 4 * KIB);
    let split = p.split_or_hedge(&ch("b")).unwrap();
    assert_eq!(
        (split.kind, split.range),
        (WorkKind::Split, 4 * KIB..8 * KIB)
    );
    assert_eq!(p.remaining(0), Some(0..4 * KIB));
}

/// A planner whose whole file is one in-flight attempt on channel "a".
fn one_block_planner(size: u64, min_segment: u64) -> Planner {
    let mut p = Planner::new(size, min_segment);
    p.block = size;
    let w = p.next(&ch("a")).unwrap();
    assert_eq!(w.range, 0..size);
    p
}

#[test]
fn split_lowers_holder_end_and_holder_stops_there() {
    let mut p = one_block_planner(16 * KIB, 4 * KIB);
    let split = p.split_or_hedge(&ch("b")).unwrap();
    assert_eq!(
        (split.kind, split.range.clone()),
        (WorkKind::Split, 8 * KIB..16 * KIB)
    );
    assert_eq!(p.remaining(0), Some(0..8 * KIB));
    assert_eq!(p.advance(0, 16 * KIB), Step::Stop);
    assert!(exactly(p.done(), 0..8 * KIB));
    assert_eq!(p.advance(split.id, 8 * KIB), Step::Stop);
    assert!(p.is_finished());
}

#[test]
fn below_twice_min_segment_hedges_the_tail_once() {
    let mut p = one_block_planner(8 * KIB - 1, 4 * KIB);
    p.advance(0, KIB);
    let hedge = p.split_or_hedge(&ch("a")).unwrap();
    assert_eq!(
        (hedge.kind, hedge.range.clone()),
        (WorkKind::Hedge, KIB..8 * KIB - 1),
        "a single channel still races its own tail"
    );
    assert_eq!(p.split_or_hedge(&ch("b")), None, "one hedge per range");
}

#[test]
fn hedge_prefers_another_channels_tail() {
    let mut p = Planner::new(12 * KIB, 4 * KIB);
    let on_b = p.next(&ch("b")).unwrap();
    let on_a = p.next(&ch("a")).unwrap();
    let last = p.next(&ch("a")).unwrap();
    p.advance(last.id, 4 * KIB);
    p.complete(last.id);
    p.advance(on_a.id, KIB);
    let hedge = p.split_or_hedge(&ch("a")).unwrap();
    assert_eq!((hedge.kind, hedge.range), (WorkKind::Hedge, on_b.range));
    let own = p.split_or_hedge(&ch("a")).unwrap();
    assert_eq!(own.range, 5 * KIB..8 * KIB);
    assert_eq!(p.split_or_hedge(&ch("c")), None);
}

#[test]
fn first_finisher_wins_and_loser_requeues_nothing() {
    let mut p = one_block_planner(6 * KIB, 4 * KIB);
    p.advance(0, KIB);
    let hedge = p.split_or_hedge(&ch("b")).unwrap();
    assert_eq!(p.advance(0, KIB), Step::Continue);
    assert_eq!(p.advance(hedge.id, 5 * KIB), Step::Stop);
    assert_eq!(p.complete(hedge.id), vec![0]);
    assert_eq!(p.advance(0, KIB), Step::Stop);
    assert!(p.complete(0).is_empty());
    p.fail(0);
    assert!(p.is_finished());
    assert_eq!(p.next(&ch("c")), None);
}

#[test]
fn failing_one_racer_keeps_range_with_the_other() {
    let mut p = one_block_planner(6 * KIB, 4 * KIB);
    let hedge = p.split_or_hedge(&ch("b")).unwrap();
    p.fail(0);
    assert_eq!(p.next(&ch("c")), None, "the hedge still covers the range");
    p.channel_down(&ch("b"));
    assert_eq!(p.next(&ch("c")).unwrap().range, 0..6 * KIB);
    assert_eq!(p.advance(hedge.id, 1), Step::Stop);
}

#[test]
fn edge_sizes_and_unknown_ids() {
    let mut empty = Planner::new(0, 0);
    assert!(empty.is_finished());
    assert_eq!(empty.split_or_hedge(&ch("a")), None);
    let mut tiny = Planner::new(100, 4 * KIB);
    let w = tiny.next(&ch("a")).unwrap();
    assert_eq!(w.range, 0..100);
    assert_eq!(tiny.advance(99, 5), Step::Stop);
    assert!(tiny.complete(99).is_empty());
    tiny.fail(99);
    assert_eq!(tiny.advance(w.id, 1000), Step::Stop);
    assert_eq!(tiny.done().total(), 100);
}

#[test]
fn resume_skips_saved_ranges_and_drops_bytes_past_size() {
    let mut saved = RangeSet::new();
    saved.insert(0..10 * KIB);
    saved.insert(20 * KIB..200 * KIB);
    let mut p = Planner::resume(32 * KIB, 4 * KIB, saved);
    assert_eq!(p.done().total(), 22 * KIB);
    let w = p.next(&ch("a")).unwrap();
    assert_eq!(w.range, 10 * KIB..14 * KIB);
}

#[test]
fn files_over_4_gib_plan_and_finish() {
    let size = 6 * GIB + 7;
    let mut p = Planner::new(size, KIB * KIB);
    let (mut high, mut turn) = (0, 0);
    while let Some(w) = p.next(&ch(CHANNELS[turn % 2])) {
        turn += 1;
        high = high.max(w.range.end);
        assert_eq!(p.advance(w.id, w.range.end - w.range.start), Step::Stop);
        p.complete(w.id);
    }
    assert!(high > u64::from(u32::MAX));
    assert!(p.is_finished());
    assert_eq!(p.done().total(), size);
}

#[test]
fn more_than_256_ranges_keep_the_longest_in_ascending_order() {
    // Every tenth range is short; the ties among the long ones go to the lower start.
    let all: Vec<ByteRange> = (0..300)
        .map(|i| [i * 100, i * 100 + if i % 10 == 0 { 5 } else { 50 }])
        .collect();
    let expected: Vec<ByteRange> = all
        .iter()
        .filter(|[start, end]| end - start == 50)
        .take(256)
        .copied()
        .collect();
    assert_eq!(expected.len(), 256);
    assert_eq!(longest_ranges(all.clone()), expected);
    assert_eq!(longest_ranges(all[..256].to_vec()), all[..256]);
}
