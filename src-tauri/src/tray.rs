//! Tray icon (FR-023): Open / Start-Stop session / Quit in the current language; left click opens.

use std::sync::{Mutex, PoisonError};

use sb_core::api::{Language, SessionMode, SessionStartReq, SessionState};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Wry};

use crate::i18n::{TRAY_TOOLTIP, Text, text};
use crate::state::AppState;
use crate::{MAIN_WINDOW, quit};

const TRAY_ID: &str = "main";
const OPEN_ID: &str = "open";
const SESSION_ID: &str = "session";
const QUIT_ID: &str = "quit";

/// Menu items whose labels follow the language and the session state.
pub struct Tray {
    open: MenuItem<Wry>,
    session: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    /// Language and "session on" the labels were last drawn with.
    shown: Mutex<(Language, bool)>,
}

/// A session counts as on until it is off or failed (then the item offers Start).
pub fn is_on(state: SessionState) -> bool {
    !matches!(state, SessionState::Off | SessionState::Error)
}

pub fn build(app: &App, lang: Language, session_on: bool) -> anyhow::Result<Tray> {
    let item =
        |id: &str, key: Text| MenuItem::with_id(app, id, text(lang, key), true, None::<&str>);
    let open = item(OPEN_ID, Text::TrayOpen)?;
    let session = item(SESSION_ID, session_text(session_on))?;
    let quit = item(QUIT_ID, Text::TrayQuit)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &session, &separator, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no app icon for the tray"))?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(TRAY_TOOLTIP)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(Tray {
        open,
        session,
        quit,
        shown: Mutex::new((lang, session_on)),
    })
}

fn session_text(on: bool) -> Text {
    if on { Text::TrayStop } else { Text::TrayStart }
}

impl Tray {
    pub fn set_language(&self, lang: Language) {
        self.redraw(|shown| shown.0 = lang);
    }

    pub fn set_session(&self, on: bool) {
        self.redraw(|shown| shown.1 = on);
    }

    fn redraw(&self, change: impl FnOnce(&mut (Language, bool))) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let before = *shown;
        change(&mut shown);
        if *shown == before {
            return;
        }
        let (lang, on) = *shown;
        let labels = [
            (&self.open, Text::TrayOpen),
            (&self.session, session_text(on)),
            (&self.quit, Text::TrayQuit),
        ];
        for (item, key) in labels {
            if let Err(e) = item.set_text(text(lang, key)) {
                tracing::warn!(error = %e, "tray label update failed");
            }
        }
    }
}

/// Brings the window back from the tray or the taskbar.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        OPEN_ID => show_main(app),
        SESSION_ID => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { toggle_session(&app).await });
        }
        QUIT_ID => {
            let app = app.clone();
            tauri::async_runtime::spawn(quit::quit(app));
        }
        _ => {}
    }
}

/// Stop works from the tray. Start runs App-only directly; System-wide opens the window instead,
/// because elevation and the VPN confirmation stay UI actions (SECURITY C5).
async fn toggle_session(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let engine = state.engine.clone();
    let session = engine.session();
    let result = if is_on(session.state) {
        engine.session_stop().await
    } else if engine.settings().mode == SessionMode::SystemWide {
        show_main(app);
        return;
    } else {
        let req = SessionStartReq {
            mode: SessionMode::AppOnly,
            confirm_vpn: false,
        };
        engine.session_start(req).await
    };
    if let Err(e) = result {
        tracing::warn!(code = ?e.code, "tray session action failed");
    }
}
