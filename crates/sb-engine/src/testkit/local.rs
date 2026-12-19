//! Fakes for the per-user platform traits: a fixed-offset `LocalClock`, an in-memory Run value and
//! a scripted apps list.

use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use sb_core::api::AutostartApproval;
use sb_core::schedule::LocalDateTime;

use crate::net::lock;
use crate::platform::{AppEntry, AppsPlatform, Autostart, LocalClock};

/// A clock at a fixed UTC offset (no DST) whose "now" the test sets.
#[derive(Debug)]
pub struct FixedClock {
    offset_min: i64,
    now_ms: AtomicI64,
}

impl FixedClock {
    pub fn new(offset_min: i64, now_ms: i64) -> Self {
        Self {
            offset_min,
            now_ms: AtomicI64::new(now_ms),
        }
    }

    pub fn set_now(&self, epoch_ms: i64) {
        self.now_ms.store(epoch_ms, Ordering::Relaxed);
    }
}

impl LocalClock for FixedClock {
    fn now_local(&self) -> LocalDateTime {
        let now = LocalDateTime::utc(self.now_ms.load(Ordering::Relaxed));
        now.plus_minutes(self.offset_min)
    }

    fn to_epoch_ms(&self, local: LocalDateTime) -> i64 {
        local.plus_minutes(-self.offset_min).as_utc_ms()
    }
}

/// In-memory Run value; `fail_writes` makes write/delete fail like a denied registry call, and
/// `corrupt_writes` stores a truncated value while reporting success (a half-written value).
#[derive(Debug)]
pub struct FakeAutostart {
    value: Mutex<Option<String>>,
    approval: Mutex<AutostartApproval>,
    fail_writes: AtomicBool,
    corrupt_writes: AtomicBool,
}

impl Default for FakeAutostart {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            approval: Mutex::new(AutostartApproval::Approved),
            fail_writes: AtomicBool::new(false),
            corrupt_writes: AtomicBool::new(false),
        }
    }
}

impl FakeAutostart {
    pub fn set_approval(&self, approval: AutostartApproval) {
        *lock(&self.approval) = approval;
    }

    pub fn set_fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::Relaxed);
    }

    pub fn set_corrupt_writes(&self, corrupt: bool) {
        self.corrupt_writes.store(corrupt, Ordering::Relaxed);
    }

    fn check_writable(&self) -> io::Result<()> {
        if self.fail_writes.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }
}

impl Autostart for FakeAutostart {
    fn read_own(&self) -> io::Result<Option<String>> {
        Ok(lock(&self.value).clone())
    }

    fn write_own(&self, command: &str) -> io::Result<()> {
        self.check_writable()?;
        let stored = if self.corrupt_writes.load(Ordering::Relaxed) {
            command.chars().take(command.chars().count() / 2).collect()
        } else {
            command.to_owned()
        };
        *lock(&self.value) = Some(stored);
        Ok(())
    }

    fn delete_own(&self) -> io::Result<()> {
        self.check_writable()?;
        *lock(&self.value) = None;
        Ok(())
    }

    fn approval(&self) -> io::Result<AutostartApproval> {
        Ok(*lock(&self.approval))
    }
}

/// Scripted "Add app" list and icons (no processes are read).
#[derive(Debug, Default)]
pub struct FakeApps {
    apps: Mutex<Vec<AppEntry>>,
    icon: Mutex<Option<Vec<u8>>>,
}

impl FakeApps {
    pub fn set_apps(&self, apps: Vec<AppEntry>) {
        *lock(&self.apps) = apps;
    }

    /// Every exe gets this icon; `None` = no icon (UI fallback).
    pub fn set_icon(&self, png: Option<Vec<u8>>) {
        *lock(&self.icon) = png;
    }
}

impl AppsPlatform for FakeApps {
    fn apps_with_connections(&self) -> Vec<AppEntry> {
        lock(&self.apps).clone()
    }

    fn exe_icon_png(&self, _exe: &Path) -> Option<Vec<u8>> {
        lock(&self.icon).clone()
    }
}

#[cfg(test)]
mod tests {
    use sb_core::schedule::LocalDate;

    use super::*;

    #[test]
    fn fixed_clock_round_trips_local_time() {
        // 2026-12-05 00:30 UTC is 02:30 on Saturday at UTC+2.
        let clock = FixedClock::new(120, 1_796_430_600_000);
        let local = clock.now_local();
        assert_eq!(
            local.date,
            LocalDate {
                year: 2026,
                month: 12,
                day: 5
            }
        );
        assert_eq!((local.weekday, local.minute), (5, 150));
        assert_eq!(clock.to_epoch_ms(local), 1_796_430_600_000);
    }
}
