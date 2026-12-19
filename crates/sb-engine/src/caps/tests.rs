//! Cap state rules that need no running engine (fail closed, M1 orphans, edits).

use std::collections::BTreeMap;

use sb_core::api::DataCapSetting;

use super::*;
use crate::ledger::Ledger;
use crate::store::{CapRecord, CapsFile, ChannelPrefs, Loaded};

const A: &str = "{00000000-0000-4000-8000-00000000000a}";
const B: &str = "{00000000-0000-4000-8000-00000000000b}";
const CAP: u64 = 20_000_000;
const TODAY: LocalDate = LocalDate {
    year: 2026,
    month: 12,
    day: 6,
};

fn setting() -> DataCapSetting {
    DataCapSetting {
        cap_bytes: CAP,
        reset_day: 1,
    }
}

fn prefs(caps: &[(&str, CapPref)]) -> ChannelsFile {
    let mut file = ChannelsFile::default();
    for (id, cap) in caps {
        let p = ChannelPrefs {
            selected: true,
            cap: *cap,
            ..ChannelPrefs::default()
        };
        file.channels.insert((*id).to_owned(), p);
    }
    file
}

fn caps_file(ids: &[&str], used: u64) -> Loaded<CapsFile> {
    let counter = sb_core::caps::Counter {
        used,
        period_start: TODAY,
        warned_period: None,
    };
    let channels: BTreeMap<_, _> = ids
        .iter()
        .map(|id| ((*id).to_owned(), CapRecord::from_counter(&counter)))
        .collect();
    Loaded::Found(CapsFile {
        channels,
        ..CapsFile::default()
    })
}

fn eval(state: &mut CapsState, prefs: &ChannelsFile, ledger: &Ledger) -> Eval {
    let to_ms = |_: LocalDate| 0;
    let now = Now {
        ledger,
        today: TODAY,
        to_ms: &to_ms,
    };
    state.evaluate(prefs, &now)
}

/// SEC-AC fail closed: a set cap counts as capped until its counter is published.
#[test]
fn set_cap_is_capped_until_counters_are_known() {
    let mut reg = Registry::new(prefs(&[(A, CapPref::Set(setting()))]));
    reg.set_cap_usage(BTreeMap::new());
    assert!(reg.is_capped(A));
    let usage = CapUsage {
        used: 0,
        period_start_at: 0,
        resets_at: 0,
        reached: false,
    };
    reg.set_cap_usage(BTreeMap::from([(A.to_owned(), usage)]));
    assert!(!reg.is_capped(A));
}

#[test]
fn unreadable_or_missing_counters_fail_closed() {
    let p = prefs(&[(A, CapPref::Set(setting()))]);
    for loaded in [Loaded::Unreadable, Loaded::Quarantined, Loaded::Missing] {
        let (mut state, lost) = CapsState::load(loaded, &p, false, TODAY);
        assert!(lost.is_empty());
        let e = eval(&mut state, &p, &Ledger::default());
        assert!(e.usage[A].reached);
    }
}

#[test]
fn lost_channels_json_turns_orphan_counters_invalid_else_drops_them() {
    let p = ChannelsFile::default();
    let (state, lost) = CapsState::load(caps_file(&[A, B], 5), &p, true, TODAY);
    assert_eq!(lost, vec![A.to_owned(), B.to_owned()]);
    assert_eq!(state.counter_ids().len(), 2);
    let (state, lost) = CapsState::load(caps_file(&[A, B], 5), &p, false, TODAY);
    assert!(lost.is_empty() && state.counter_ids().is_empty());
}

#[test]
fn turning_a_cap_on_ignores_earlier_ledger_bytes_and_invalid_keeps_usage() {
    let ledger = Ledger::default();
    ledger.record(A, 1_000, 0);
    let to_ms = |_: LocalDate| 0;
    let now = Now {
        ledger: &ledger,
        today: TODAY,
        to_ms: &to_ms,
    };
    let mut state = CapsState::default();
    let set = CapPref::Set(setting());
    state.apply_setting(A, (CapPref::Off, set), &now);
    ledger.record(A, 7, 3);
    let e = state.evaluate(&prefs(&[(A, set)]), &now);
    assert_eq!(e.usage[A].used, 10);

    let (mut state, _) =
        CapsState::load(caps_file(&[B], 42), &ChannelsFile::default(), true, TODAY);
    state.apply_setting(B, (CapPref::Invalid, set), &now);
    let e = state.evaluate(&prefs(&[(B, set)]), &now);
    assert_eq!(e.usage[B].used, 42);
    assert_eq!(e.stops[B], ledger.total(B) + CAP - 42);
}
