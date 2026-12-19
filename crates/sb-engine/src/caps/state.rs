//! Cap counters in memory: what the ledger moved since the last look, period rolls, the 90 %
//! warning and the ledger stops. Pure state; the engine locks it (registry → caps → ledger order).

use std::collections::{BTreeMap, HashMap};

use sb_core::api::{ChannelId, DataCapSetting};
use sb_core::caps::{Counter, Level, period_start};
use sb_core::schedule::LocalDate;

use crate::channels::cap_of;
use crate::ledger::Ledger;
use crate::store::{CapPref, CapRecord, CapsFile, ChannelsFile, Loaded};

/// Usage of one set cap as the registry publishes it (`Channel.cap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapUsage {
    pub used: u64,
    pub period_start_at: i64,
    pub resets_at: i64,
    pub reached: bool,
}

/// One evaluation of every cap.
#[derive(Debug, Default)]
pub(crate) struct Eval {
    pub usage: BTreeMap<ChannelId, CapUsage>,
    pub stops: HashMap<ChannelId, u64>,
    /// Counters moved since the last evaluation.
    pub moved: bool,
    /// A period rolled over (usage dropped to 0).
    pub rolled: bool,
    /// Channels whose 90 % toast is due now (once per period).
    pub warnings: Vec<ChannelId>,
}

/// What one counter took in from the ledger.
struct Intake {
    total: u64,
    moved: bool,
    rolled: bool,
}

/// One set cap's evaluation.
struct One {
    usage: CapUsage,
    stop: u64,
    warn: bool,
    intake: Intake,
}

impl Eval {
    fn add(&mut self, id: &ChannelId, one: One) {
        self.moved |= one.intake.moved;
        self.rolled |= one.intake.rolled;
        if one.warn {
            self.warnings.push(id.clone());
        }
        self.stops.insert(id.clone(), one.stop);
        self.usage.insert(id.clone(), one.usage);
    }
}

#[derive(Debug, Default)]
pub(crate) struct CapsState {
    counters: BTreeMap<ChannelId, Counter>,
    /// Ledger total each counter has taken in so far.
    seen: HashMap<ChannelId, u64>,
    dirty: bool,
}

/// What an evaluation reads besides the counters.
pub(crate) struct Now<'a> {
    pub ledger: &'a Ledger,
    pub today: LocalDate,
    /// Local midnight of a date in epoch ms.
    pub to_ms: &'a dyn Fn(LocalDate) -> i64,
}

/// R43 fail closed: a set cap whose counter is unknown starts the period as reached.
fn reached_counter(setting: &DataCapSetting, today: LocalDate) -> Counter {
    let mut counter = Counter::new(setting.reset_day, today);
    counter.add(setting.cap_bytes);
    counter
}

impl CapsState {
    /// Counters from caps.json. Without a lost channels.json, a counter whose cap is off is
    /// dropped; with one, those ids are returned (M1: they become `Invalid`). Every set cap without
    /// a counter (caps.json missing, corrupt or unreadable) counts as reached.
    pub(crate) fn load(
        caps: Loaded<CapsFile>,
        prefs: &ChannelsFile,
        prefs_lost: bool,
        today: LocalDate,
    ) -> (Self, Vec<ChannelId>) {
        let mut state = Self::default();
        if let Some(file) = caps.found() {
            for (id, rec) in &file.channels {
                if let Some(counter) = rec.to_counter() {
                    state.counters.insert(id.clone(), counter);
                    state.seen.insert(id.clone(), 0);
                }
            }
        }
        let orphans = state.ids_where(|id| cap_of(prefs, id) == CapPref::Off);
        let mut lost = Vec::new();
        if prefs_lost {
            lost = orphans;
        } else {
            state.dirty |= !orphans.is_empty();
            for id in orphans {
                state.forget(&id);
            }
        }
        state.fail_closed_missing(prefs, today);
        (state, lost)
    }

    fn ids_where(&self, keep: impl Fn(&str) -> bool) -> Vec<ChannelId> {
        self.counters
            .keys()
            .filter(|id| keep(id))
            .cloned()
            .collect()
    }

    fn fail_closed_missing(&mut self, prefs: &ChannelsFile, today: LocalDate) {
        let mut count = 0usize;
        for (id, p) in &prefs.channels {
            if let CapPref::Set(setting) = p.cap
                && !self.counters.contains_key(id)
            {
                self.counters
                    .insert(id.clone(), reached_counter(&setting, today));
                self.seen.insert(id.clone(), 0);
                count += 1;
            }
        }
        if count > 0 {
            self.dirty = true;
            tracing::warn!(caps = count, "cap counters unknown, counted as reached");
        }
    }

    fn forget(&mut self, id: &str) {
        self.counters.remove(id);
        self.seen.remove(id);
    }

    /// Ids with a stored counter.
    #[cfg(test)]
    pub(crate) fn counter_ids(&self) -> Vec<ChannelId> {
        self.counters.keys().cloned().collect()
    }

    /// A user edit of the setting. On: counting starts at 0 now (earlier ledger bytes don't
    /// count). Changed or from `Invalid`: usage kept, a new reset day replaces the period start.
    /// Off: the counter is dropped.
    pub(crate) fn apply_setting(
        &mut self,
        id: &str,
        (prev, next): (CapPref, CapPref),
        now: &Now<'_>,
    ) {
        let (ledger, today) = (now.ledger, now.today);
        self.dirty = true;
        let CapPref::Set(setting) = next else {
            self.forget(id);
            return;
        };
        let keep = !matches!(prev, CapPref::Off);
        match self.counters.get_mut(id).filter(|_| keep) {
            Some(counter) => {
                let day_changed =
                    !matches!(prev, CapPref::Set(old) if old.reset_day == setting.reset_day);
                if day_changed {
                    counter.period_start = period_start(setting.reset_day, today);
                }
            }
            None => {
                self.counters
                    .insert(id.to_owned(), Counter::new(setting.reset_day, today));
                self.seen.insert(id.to_owned(), ledger.total(id));
            }
        }
    }

    /// "Reset now" on a set cap: usage 0, warning re-armed, counting from now.
    pub(crate) fn reset(&mut self, id: &str, setting: &DataCapSetting, now: &Now<'_>) {
        let (ledger, today) = (now.ledger, now.today);
        let start = period_start(setting.reset_day, today);
        self.counters
            .entry(id.to_owned())
            .or_insert_with(|| Counter::new(setting.reset_day, today))
            .reset(start);
        self.seen.insert(id.to_owned(), ledger.total(id));
        self.dirty = true;
    }

    /// Takes in new ledger bytes, rolls periods and computes usage, warnings and ledger stops.
    pub(crate) fn evaluate(&mut self, prefs: &ChannelsFile, now: &Now<'_>) -> Eval {
        let mut eval = Eval::default();
        for (id, p) in &prefs.channels {
            match p.cap {
                CapPref::Set(setting) => {
                    let one = self.evaluate_one(id, &setting, now);
                    eval.add(id, one);
                }
                CapPref::Invalid => {
                    eval.stops.insert(id.clone(), 0);
                }
                CapPref::Off => {}
            }
        }
        self.dirty |= eval.moved || eval.rolled || !eval.warnings.is_empty();
        eval
    }

    fn evaluate_one(&mut self, id: &ChannelId, setting: &DataCapSetting, now: &Now<'_>) -> One {
        let (counter, intake) = self.take_in(id, setting, now);
        let cap = setting.cap_bytes;
        let warn = counter.take_warning(cap);
        let next = sb_core::caps::next_reset(setting.reset_day, now.today);
        let usage = CapUsage {
            used: counter.used,
            period_start_at: (now.to_ms)(counter.period_start),
            resets_at: (now.to_ms)(next),
            reached: counter.level(cap) == Level::Reached,
        };
        let stop = intake
            .total
            .saturating_add(cap.saturating_sub(counter.used));
        One {
            usage,
            stop,
            warn,
            intake,
        }
    }

    /// Rolls the period, then adds what the ledger moved since the last look.
    fn take_in(
        &mut self,
        id: &ChannelId,
        setting: &DataCapSetting,
        now: &Now<'_>,
    ) -> (&mut Counter, Intake) {
        let total = now.ledger.total(id);
        let counter = self
            .counters
            .entry(id.clone())
            .or_insert_with(|| reached_counter(setting, now.today));
        let seen = self.seen.entry(id.clone()).or_insert(total);
        let rolled = counter.roll(setting.reset_day, now.today);
        if rolled {
            tracing::info!(channel = %id, "cap period reset");
        }
        let fresh = total.saturating_sub(*seen);
        *seen = total;
        counter.add(fresh);
        let moved = fresh > 0;
        (
            counter,
            Intake {
                total,
                moved,
                rolled,
            },
        )
    }

    /// The file to write when something changed since the last snapshot.
    pub(crate) fn take_snapshot(&mut self) -> Option<CapsFile> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let channels = self
            .counters
            .iter()
            .map(|(id, c)| (id.clone(), CapRecord::from_counter(c)))
            .collect();
        Some(CapsFile {
            channels,
            ..CapsFile::default()
        })
    }

    /// A failed save is retried on the next flush.
    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}
