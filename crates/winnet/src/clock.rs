//! Local wall clock with Windows' own dynamic time-zone rules (D19), for the `LocalClock` trait.
//! Calendar math and the DST walk come from `sb_core::schedule`; only the UTC <-> local conversion is Win32.

use std::io;

use sb_core::schedule::{LocalDate, LocalDateTime, MS_PER_MINUTE, now_ms, resolve_local};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx,
};

const TIME_ZONE_ID_INVALID: u32 = u32::MAX;
const MINUTES_PER_HOUR: u16 = 60;

/// The current local date, weekday and minute.
pub fn now_local() -> io::Result<LocalDateTime> {
    local_of(&zone()?, now_ms())
}

/// Epoch ms of a local minute. A minute skipped by DST maps to the next valid minute; a repeated
/// minute to its first occurrence.
pub fn to_epoch_ms(local: LocalDateTime) -> io::Result<i64> {
    let tz = zone()?;
    resolve_local(local, |l| utc_of(&tz, l), |u| local_of(&tz, u))?
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))
}

fn zone() -> io::Result<DYNAMIC_TIME_ZONE_INFORMATION> {
    // SAFETY: plain-data struct; the OS fills it.
    let mut tz: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `tz` is a writable local.
    if unsafe { GetDynamicTimeZoneInformation(&mut tz) } == TIME_ZONE_ID_INVALID {
        return Err(io::Error::last_os_error());
    }
    Ok(tz)
}

fn local_of(tz: &DYNAMIC_TIME_ZONE_INFORMATION, utc_ms: i64) -> io::Result<LocalDateTime> {
    let utc = to_systemtime(LocalDateTime::utc(utc_ms));
    let mut local = SYSTEMTIME::default();
    // SAFETY: all three pointers are valid locals for the duration of the call.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(tz, &utc, &mut local) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(from_systemtime(&local))
}

fn utc_of(tz: &DYNAMIC_TIME_ZONE_INFORMATION, local: LocalDateTime) -> io::Result<i64> {
    let local = to_systemtime(local);
    let mut utc = SYSTEMTIME::default();
    // SAFETY: all three pointers are valid locals for the duration of the call.
    if unsafe { TzSpecificLocalTimeToSystemTimeEx(tz, &local, &mut utc) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // The UTC fields read as a zone-less calendar minute are exactly the epoch minute.
    Ok(from_systemtime(&utc).to_minutes() * MS_PER_MINUTE)
}

/// Calendar fields of a zone-less minute (seconds zero: the clock works in minutes).
fn to_systemtime(at: LocalDateTime) -> SYSTEMTIME {
    // Bounded by construction: hour 0..24, minute 0..60, month/day from the calendar.
    SYSTEMTIME {
        wYear: at.date.year as u16,
        wMonth: u16::from(at.date.month),
        wDayOfWeek: 0,
        wDay: u16::from(at.date.day),
        wHour: at.minute / MINUTES_PER_HOUR,
        wMinute: at.minute % MINUTES_PER_HOUR,
        wSecond: 0,
        wMilliseconds: 0,
    }
}

fn from_systemtime(st: &SYSTEMTIME) -> LocalDateTime {
    let date = LocalDate {
        year: i32::from(st.wYear),
        month: st.wMonth as u8,
        day: st.wDay as u8,
    };
    LocalDateTime::on(date, st.wHour * MINUTES_PER_HOUR + st.wMinute)
}
