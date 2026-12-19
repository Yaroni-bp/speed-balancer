//! `lastContactAt` / `connected` (FR-050): any valid host message is contact; persisted at most once
//! a minute; `connected` = contact within 2 h (the extension pings at browser start and hourly).

const CONNECTED_FOR_MS: i64 = 2 * 60 * 60 * 1000;
const PERSIST_EVERY_MS: i64 = 60 * 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Contact {
    last: Option<i64>,
    persisted: Option<i64>,
    connected: bool,
}

/// What a contact asks the engine to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// Save `lastContactAt` now (the last save is a minute old or more).
    pub persist: bool,
    /// `connected` changed: emit `browser:changed`.
    pub flipped: bool,
}

fn within(last: Option<i64>, now_ms: i64) -> bool {
    last.is_some_and(|at| now_ms.saturating_sub(at) < CONNECTED_FOR_MS)
}

impl Contact {
    /// From the saved value at launch.
    pub(crate) fn new(last: Option<i64>, now_ms: i64) -> Self {
        Self {
            last,
            persisted: last,
            connected: within(last, now_ms),
        }
    }

    pub(crate) fn record(&mut self, now_ms: i64) -> Recorded {
        self.last = Some(now_ms);
        let persist = self
            .persisted
            .is_none_or(|at| now_ms.saturating_sub(at) >= PERSIST_EVERY_MS);
        if persist {
            self.persisted = Some(now_ms);
        }
        Recorded {
            persist,
            flipped: self.refresh(now_ms),
        }
    }

    /// Re-evaluates `connected` (minute tick); true on a flip.
    pub(crate) fn refresh(&mut self, now_ms: i64) -> bool {
        let connected = within(self.last, now_ms);
        let flipped = connected != self.connected;
        self.connected = connected;
        flipped
    }

    pub(crate) fn last(&self) -> Option<i64> {
        self.last
    }

    pub(crate) fn connected(&self) -> bool {
        self.connected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60 * 1000;

    #[test]
    fn persisted_at_most_once_a_minute() {
        let mut c = Contact::new(None, 0);
        assert!(c.record(0).persist);
        assert!(!c.record(30 * 1000).persist);
        assert!(!c.record(MIN - 1).persist);
        assert!(c.record(MIN).persist);
        assert_eq!(c.last(), Some(MIN));
    }

    #[test]
    fn connected_within_two_hours_and_flips_reported() {
        let mut c = Contact::new(None, 0);
        assert!(!c.connected());
        assert!(c.record(0).flipped);
        assert!(!c.record(MIN).flipped);
        assert!(!c.refresh(MIN + 120 * MIN - 1));
        assert!(c.refresh(MIN + 120 * MIN));
        assert!(!c.connected());
        let restarted = Contact::new(Some(10 * MIN), 20 * MIN);
        assert!(restarted.connected());
    }
}
