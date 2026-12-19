//! Windows toasts for finished and failed downloads (FR-024), schedule transitions (FR-045) and
//! the 90 % data cap (FR-059, once per period; the core decides when).
//! While the window is on screen the UI shows its own in-app toast, so the native one appears only
//! when the app sits in the tray.

use sb_core::api::{DownloadState, DownloadSummary, Language};
use sb_core::schedule::LocalDate;
use sb_engine::platform::{CapToast, ScheduleToast};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::MAIN_WINDOW;
use crate::i18n::{
    CAP_PLACEHOLDER, CHANNEL_PLACEHOLDER, DATE_PLACEHOLDER, TIME_PLACEHOLDER, Text,
    USED_PLACEHOLDER, text,
};

/// Toast for a download that just reached `completed` or `error`; other states show nothing.
pub fn download_finished(app: &AppHandle, lang: Language, item: &DownloadSummary) {
    let title = match item.state {
        DownloadState::Completed => text(lang, Text::ToastDoneTitle),
        DownloadState::Error => text(lang, Text::ToastFailedTitle),
        _ => return,
    };
    if window_on_screen(app) {
        return;
    }
    if let Err(e) = show(app, title, &item.name) {
        tracing::warn!(download_id = %item.id, error = %e, "toast failed");
    }
}

/// "Downloads paused until 01:00" / "Schedule: downloads started" after a gate transition that
/// moved at least one download (FR-045); only while the window is hidden. Never wakes the PC.
pub fn schedule_moved(app: &AppHandle, lang: Language, toast: ScheduleToast) {
    if window_on_screen(app) {
        return;
    }
    let (title, body) = if toast.opened {
        (Text::ScheduleStartedTitle, Text::ScheduleStartedBody)
    } else {
        (Text::SchedulePausedTitle, Text::SchedulePausedBody)
    };
    let time = clock_time(toast.minute);
    let fill = |key| text(lang, key).replace(TIME_PLACEHOLDER, &time);
    if let Err(e) = show(app, &fill(title), &fill(body)) {
        tracing::warn!(error = %e, "schedule toast failed");
    }
}

/// "Phone: 90% of the data cap used" with used, cap and reset date; only while the window is
/// hidden (the UI shows its own toast from `channels:changed`).
pub fn cap_warning(app: &AppHandle, lang: Language, toast: &CapToast) {
    if window_on_screen(app) {
        return;
    }
    let (used, cap) = (bytes(lang, toast.used_bytes), bytes(lang, toast.cap_bytes));
    let date = local_date(lang, toast.resets_on);
    let fill = |key| {
        text(lang, key)
            .replace(CHANNEL_PLACEHOLDER, &toast.channel)
            .replace(USED_PLACEHOLDER, &used)
            .replace(CAP_PLACEHOLDER, &cap)
            .replace(DATE_PLACEHOLDER, &date)
    };
    if let Err(e) = show(app, &fill(Text::Cap90Title), &fill(Text::Cap90Body)) {
        tracing::warn!(error = %e, "cap toast failed");
    }
}

/// 1024-based MB/GB with one decimal, in integers (the UI's `bytesParts` for these sizes).
fn bytes(lang: Language, value: u64) -> String {
    let (divisor, unit) = if value >= GIB {
        (GIB, Text::UnitGb)
    } else {
        (MIB, Text::UnitMb)
    };
    let tenths = u128::from(value) * 10 / u128::from(divisor);
    let separator = match lang {
        Language::Uk => ',',
        Language::En => '.',
    };
    format!(
        "{}{separator}{} {}",
        tenths / 10,
        tenths % 10,
        text(lang, unit)
    )
}

/// `05.01.2027` (uk) / `2027-01-05` (en).
fn local_date(lang: Language, d: LocalDate) -> String {
    match lang {
        Language::Uk => format!("{:02}.{:02}.{:04}", d.day, d.month, d.year),
        Language::En => format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
    }
}

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

fn show(app: &AppHandle, title: &str, body: &str) -> tauri_plugin_notification::Result<()> {
    app.notification().builder().title(title).body(body).show()
}

/// 24-h "HH:MM" of a minute of day (the schedule's own wall-clock value).
fn clock_time(minute: u16) -> String {
    format!(
        "{:02}:{:02}",
        minute / MINUTES_PER_HOUR,
        minute % MINUTES_PER_HOUR
    )
}

const MINUTES_PER_HOUR: u16 = 60;

fn window_on_screen(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW)
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}
