//! Main/backup eligibility (FR-055, FR-056, FR-019 CR-2; ARCHITECTURE §16.2, D26): the only rule for
//! which channels get new work. HTTP planner, peer picker, seed gate, `Session` and helper specs read it.

use std::collections::BTreeSet;

use crate::api::{Channel, ChannelHealth, ChannelId, ChannelRole};

/// What the rule needs to know about one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelView<'a> {
    pub id: &'a ChannelId,
    pub selected: bool,
    pub health: ChannelHealth,
    pub bind_failed: bool,
    pub role: ChannelRole,
}

impl<'a> From<&'a Channel> for ChannelView<'a> {
    fn from(c: &'a Channel) -> Self {
        Self {
            id: &c.id,
            selected: c.selected,
            health: c.health,
            bind_failed: c.bind_failed,
            role: c.role,
        }
    }
}

/// Channels whose data cap is reached (L04). Empty until caps are counted (T054).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapState {
    capped: BTreeSet<ChannelId>,
}

impl CapState {
    pub fn is_capped(&self, id: &str) -> bool {
        self.capped.contains(id)
    }
}

impl FromIterator<ChannelId> for CapState {
    fn from_iter<I: IntoIterator<Item = ChannelId>>(iter: I) -> Self {
        Self {
            capped: iter.into_iter().collect(),
        }
    }
}

/// Channels that get new work now (sorted, unique) and the two session flags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Eligibility {
    pub ids: Vec<ChannelId>,
    /// No main qualifies, so backups carry new work.
    pub using_backup: bool,
    /// Every selected channel is a backup, so they act as main (`using_backup` stays false).
    pub no_main: bool,
}

impl Eligibility {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|e| e == id)
    }
}

/// Candidates = selected ∧ health ok ∧ ¬bindFailed ∧ ¬capped. Main candidates win; else backup
/// candidates. Pure and total: any input (empty, duplicates) gives a value, never a panic.
pub fn eligible(channels: &[ChannelView<'_>], caps: &CapState) -> Eligibility {
    let candidates = |role: ChannelRole| -> Vec<ChannelId> {
        channels
            .iter()
            .filter(|c| c.role == role && is_candidate(c, caps))
            .map(|c| c.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    let main = candidates(ChannelRole::Main);
    if !main.is_empty() {
        return Eligibility {
            ids: main,
            ..Eligibility::default()
        };
    }
    let backup = candidates(ChannelRole::Backup);
    if backup.is_empty() {
        return Eligibility::default();
    }
    let no_main = channels
        .iter()
        .filter(|c| c.selected)
        .all(|c| c.role == ChannelRole::Backup);
    Eligibility {
        ids: backup,
        using_backup: !no_main,
        no_main,
    }
}

/// `checking`, `noInternet` and `disconnected` are never "health ok".
fn is_candidate(c: &ChannelView<'_>, caps: &CapState) -> bool {
    c.selected && c.health == ChannelHealth::Ok && !c.bind_failed && !caps.is_capped(c.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ChannelHealth::{Checking, Disconnected, NoInternet, Ok};
    use ChannelRole::{Backup, Main};

    struct Row {
        id: ChannelId,
        selected: bool,
        health: ChannelHealth,
        bind_failed: bool,
        role: ChannelRole,
    }

    fn row(id: &str, role: ChannelRole, health: ChannelHealth) -> Row {
        Row {
            id: id.to_owned(),
            selected: true,
            health,
            bind_failed: false,
            role,
        }
    }

    fn unselected(mut r: Row) -> Row {
        r.selected = false;
        r
    }

    fn bind_failed(mut r: Row) -> Row {
        r.bind_failed = true;
        r
    }

    fn run(rows: &[Row], caps: &CapState) -> Eligibility {
        let views: Vec<ChannelView<'_>> = rows
            .iter()
            .map(|r| ChannelView {
                id: &r.id,
                selected: r.selected,
                health: r.health,
                bind_failed: r.bind_failed,
                role: r.role,
            })
            .collect();
        eligible(&views, caps)
    }

    fn ids(e: &Eligibility) -> Vec<&str> {
        e.ids.iter().map(String::as_str).collect()
    }

    fn none() -> CapState {
        CapState::default()
    }

    #[test]
    fn a_usable_main_excludes_every_backup() {
        let rows = [
            row("b", Backup, Ok),
            row("a", Main, Ok),
            row("c", Main, NoInternet),
        ];
        let got = run(&rows, &none());
        assert_eq!(ids(&got), ["a"]);
        assert!(!got.using_backup && !got.no_main);
    }

    #[test]
    fn no_usable_main_turns_backups_into_main_with_the_flag() {
        let rows = [
            row("m1", Main, NoInternet),
            row("m2", Main, Checking),
            bind_failed(row("m3", Main, Ok)),
            row("b2", Backup, Ok),
            row("b1", Backup, Ok),
            row("b3", Backup, Disconnected),
        ];
        let got = run(&rows, &none());
        assert_eq!(ids(&got), ["b1", "b2"]);
        assert!(got.using_backup && !got.no_main);
    }

    #[test]
    fn all_selected_backup_act_as_main() {
        let rows = [
            row("b1", Backup, Ok),
            row("b2", Backup, NoInternet),
            unselected(row("m", Main, Ok)),
        ];
        let got = run(&rows, &none());
        assert_eq!(ids(&got), ["b1"]);
        assert!(got.no_main && !got.using_backup);
    }

    #[test]
    fn unselected_channels_are_never_eligible_even_when_healthy() {
        let rows = [
            unselected(row("m", Main, Ok)),
            unselected(row("metered", Main, Ok)),
            unselected(row("b", Backup, Ok)),
        ];
        assert_eq!(run(&rows, &none()), Eligibility::default());
    }

    #[test]
    fn capped_channels_are_not_eligible() {
        let rows = [row("m", Main, Ok), row("b", Backup, Ok)];
        let caps: CapState = ["m".to_owned()].into_iter().collect();
        let got = run(&rows, &caps);
        assert_eq!(ids(&got), ["b"]);
        assert!(got.using_backup);
        let all: CapState = ["m".to_owned(), "b".to_owned()].into_iter().collect();
        assert_eq!(run(&rows, &all), Eligibility::default());
    }

    /// Only `Ok` counts; every other health is "not ok" for mains and backups alike.
    #[test]
    fn only_health_ok_counts() {
        for health in [Checking, NoInternet, Disconnected] {
            let rows = [row("m", Main, health), row("b", Backup, health)];
            assert_eq!(run(&rows, &none()), Eligibility::default(), "{health:?}");
        }
    }

    #[test]
    fn total_on_empty_duplicate_and_unusable_input() {
        assert_eq!(run(&[], &none()), Eligibility::default());
        let dupes = [row("a", Main, Ok), row("a", Main, Ok), row("a", Backup, Ok)];
        let got = run(&dupes, &none());
        assert_eq!(ids(&got), ["a"]);
        let unusable = [
            unselected(row("a", Main, Ok)),
            bind_failed(row("b", Main, Ok)),
            row("c", Backup, NoInternet),
        ];
        assert_eq!(run(&unusable, &none()), Eligibility::default());
        assert!(!got.contains("z") && got.contains("a"));
    }
}
