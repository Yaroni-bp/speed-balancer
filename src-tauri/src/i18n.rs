//! Tray and toast strings (same wording as `src/shared/i18n` keys `tray.*` and `toast.*`).

use sb_core::api::Language;

/// Native text the shell shows outside the webview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    TrayOpen,
    TrayStart,
    TrayStop,
    TrayQuit,
    ToastDoneTitle,
    ToastFailedTitle,
    /// `notify.schedule.*`; `{time}` is replaced by the caller.
    SchedulePausedTitle,
    SchedulePausedBody,
    ScheduleStartedTitle,
    ScheduleStartedBody,
    /// `notify.cap90.*`; `{channel}`, `{used}`, `{cap}`, `{date}` are replaced by the caller.
    Cap90Title,
    Cap90Body,
    UnitGb,
    UnitMb,
}

/// Placeholder in the schedule toast strings (same as the UI's i18n).
pub const TIME_PLACEHOLDER: &str = "{time}";
/// Placeholders in the 90 % cap toast (same as the UI's i18n).
pub const CHANNEL_PLACEHOLDER: &str = "{channel}";
pub const USED_PLACEHOLDER: &str = "{used}";
pub const CAP_PLACEHOLDER: &str = "{cap}";
pub const DATE_PLACEHOLDER: &str = "{date}";

pub const TRAY_TOOLTIP: &str = "Speed Balancer";

pub fn text(lang: Language, key: Text) -> &'static str {
    match lang {
        Language::Uk => uk(key),
        Language::En => en(key),
    }
}

fn uk(key: Text) -> &'static str {
    match key {
        Text::TrayOpen => "Відкрити Speed Balancer",
        Text::TrayStart => "Почати сесію",
        Text::TrayStop => "Зупинити сесію",
        Text::TrayQuit => "Вийти",
        Text::ToastDoneTitle => "Завантаження завершено",
        Text::ToastFailedTitle => "Не вдалося завантажити",
        Text::SchedulePausedTitle => "Завантаження призупинено до {time}",
        Text::SchedulePausedBody => {
            "Так налаштовано розклад. Щоб почати раніше — «Почати зараз» у меню завантаження."
        }
        Text::ScheduleStartedTitle => "Розклад: завантаження почалися",
        Text::ScheduleStartedBody => "Триватимуть до {time}.",
        Text::Cap90Title => "{channel}: використано 90 % ліміту даних",
        Text::Cap90Body => {
            "{used} з {cap}. Коли дійде до {cap}, канал перестане працювати до {date}."
        }
        Text::UnitGb => "ГБ",
        Text::UnitMb => "МБ",
    }
}

fn en(key: Text) -> &'static str {
    match key {
        Text::TrayOpen => "Open Speed Balancer",
        Text::TrayStart => "Start session",
        Text::TrayStop => "Stop session",
        Text::TrayQuit => "Quit",
        Text::ToastDoneTitle => "Download finished",
        Text::ToastFailedTitle => "Download failed",
        Text::SchedulePausedTitle => "Downloads paused until {time}",
        Text::SchedulePausedBody => {
            "That's your schedule. To start earlier, use Start now in the download's menu."
        }
        Text::ScheduleStartedTitle => "Schedule: downloads started",
        Text::ScheduleStartedBody => "They run until {time}.",
        Text::Cap90Title => "{channel}: 90% of the data cap used",
        Text::Cap90Body => "{used} of {cap}. At {cap} the channel stops being used until {date}.",
        Text::UnitGb => "GB",
        Text::UnitMb => "MB",
    }
}

/// First-run UI language from the Windows locale (`uk-UA` → Ukrainian, anything else → English).
pub fn os_language() -> Language {
    let ukrainian = winnet::locale::user_locale()
        .is_some_and(|l| l.eq_ignore_ascii_case("uk") || l.to_ascii_lowercase().starts_with("uk-"));
    if ukrainian {
        Language::Uk
    } else {
        Language::En
    }
}
