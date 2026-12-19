//! Browser handoffs (L01, ARCHITECTURE §15.7, contracts/handoff-pipe.md §App handling): re-validation,
//! rate window, offer queue, in-memory cookie context, `lastContactAt`. An offer never triggers a
//! request: the first one comes from the user's `link_probe`/`download_add` (SECURITY R23).

mod book;
mod contact;
mod ctx;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_core::api::{
    AppError, BrowserIntegration, ErrorCode, ExtensionBrowser, ExtensionDirs, ExtensionFolderReq,
    HandoffIdReq, HandoffOffer,
};
use sb_core::handoff::{AppRefuseReason, AppReply, HostMsg, Validated, validate_pipe};
use sb_core::redact::Redacted;
use url::Url;

use book::{Admit, Book};
use contact::Contact;
pub use ctx::HandoffCtx;

use crate::engine::{Engine, now_ms};
use crate::http::run_blocking;
use crate::net::lock;
use crate::platform::EngineEvent;

/// TTL sweep and `connected` re-check (handoff-pipe.md §App handling step 5).
const SWEEP_EVERY: Duration = Duration::from_secs(60);
/// `<exe dir>\extension\<browser>\manifest.json` marks an installed extension build.
const EXTENSION_ROOT: &str = "extension";
const CHROMIUM_DIR: &str = "chromium";
const FIREFOX_DIR: &str = "firefox";
const MANIFEST: &str = "manifest.json";

/// Monotonic time (TTL, rate window) and wall-clock ms (`receivedAt`, `lastContactAt`) of one event.
#[derive(Debug, Clone, Copy)]
pub struct HandoffNow {
    pub instant: Instant,
    pub ms: i64,
}

impl HandoffNow {
    pub fn current() -> Self {
        Self {
            instant: Instant::now(),
            ms: now_ms(),
        }
    }
}

/// The app's own dir and the extension folder found under it at startup.
#[derive(Default)]
struct ExtensionPaths {
    exe_dir: Option<PathBuf>,
    chromium: Option<PathBuf>,
    firefox: Option<PathBuf>,
}

/// Handoff state held by `Engine`.
pub(crate) struct HandoffState {
    book: Mutex<Book>,
    contact: Mutex<Contact>,
    extension: Mutex<ExtensionPaths>,
}

impl HandoffState {
    pub(crate) fn new(last_contact: Option<i64>) -> Self {
        Self {
            book: Mutex::default(),
            contact: Mutex::new(Contact::new(last_contact, now_ms())),
            extension: Mutex::default(),
        }
    }

    /// Quit: offers and their ctx go with the process, dropped explicitly anyway.
    pub(crate) fn clear(&self) {
        lock(&self.book).clear();
    }
}

/// The installed extension folder of `browser` under `exe_dir`, when it holds its `manifest.json`.
/// Blocking file check; used at startup and again by `extension_open_folder`.
pub fn extension_dir(exe_dir: &Path, browser: ExtensionBrowser) -> Option<PathBuf> {
    let name = match browser {
        ExtensionBrowser::Chromium => CHROMIUM_DIR,
        ExtensionBrowser::Firefox => FIREFOX_DIR,
    };
    let dir = exe_dir.join(EXTENSION_ROOT).join(name);
    dir.join(MANIFEST).is_file().then_some(dir)
}

/// The path as text for the UI (non-Unicode paths read as missing).
fn shown(dir: Option<&PathBuf>) -> Option<String> {
    dir.and_then(|d| d.to_str()).map(str::to_owned)
}

/// Sweeps expired offers and re-checks `connected` once a minute.
pub(crate) async fn run_ticker(engine: Arc<Engine>) {
    loop {
        tokio::time::sleep(SWEEP_EVERY).await;
        engine.handoff_sweep(HandoffNow::current());
    }
}

fn refused(id: Option<String>, reason: AppRefuseReason) -> AppReply {
    AppReply::Refused { id, reason }
}

impl Engine {
    /// One pipe message: re-validated here (the host's checks are not trusted), then handled.
    pub fn handoff_message(self: &Arc<Self>, msg: &HostMsg) -> AppReply {
        self.handoff_message_at(msg, HandoffNow::current())
    }

    /// `handoff_message` at a given time (tests drive the rate window and TTL with it).
    pub fn handoff_message_at(self: &Arc<Self>, msg: &HostMsg, now: HandoffNow) -> AppReply {
        match validate_pipe(msg) {
            Ok(valid) => self.handoff_offer_at(valid, now),
            Err(_) => refused(None, AppRefuseReason::Invalid),
        }
    }

    /// A validated message: contact recorded; a handoff is queued, refused or (known id) re-accepted.
    pub fn handoff_offer(self: &Arc<Self>, msg: Validated) -> AppReply {
        self.handoff_offer_at(msg, HandoffNow::current())
    }

    fn handoff_offer_at(self: &Arc<Self>, msg: Validated, now: HandoffNow) -> AppReply {
        self.record_contact(now);
        let h = match msg {
            Validated::Ping => return AppReply::Pong {},
            Validated::Handoff(h) => h,
        };
        let admitted = lock(&self.handoff.book).admit(&h, now.instant, now.ms);
        match admitted {
            Admit::New(offer) => {
                self.log_offer(&offer);
                self.emit(EngineEvent::Handoff(offer));
                AppReply::Accepted { id: h.id }
            }
            Admit::Known => AppReply::Accepted { id: h.id },
            Admit::Refused(reason) => refused(Some(h.id), reason),
        }
    }

    fn log_offer(&self, offer: &HandoffOffer) {
        match Url::parse(&offer.url) {
            Ok(url) => {
                tracing::info!(handoff_id = %offer.id, url = %Redacted(&url), "handoff offered")
            }
            Err(_) => tracing::info!(handoff_id = %offer.id, "handoff offered"),
        }
    }

    fn record_contact(self: &Arc<Self>, now: HandoffNow) {
        let recorded = lock(&self.handoff.contact).record(now.ms);
        if recorded.persist {
            let engine = self.clone();
            tokio::spawn(async move { engine.save_contact(now.ms).await });
        }
        if recorded.flipped {
            self.emit(EngineEvent::BrowserChanged(self.browser_integration()));
        }
    }

    /// Through the one settings writer, so a settings save keeps it too.
    async fn save_contact(&self, at: i64) {
        let written = self.write_settings(|file| {
            file.last_contact_at = Some(at);
            Ok(())
        });
        if let Ok(written) = written.await
            && let Err(e) = written.saved
        {
            tracing::warn!(error = %e, "saving lastContactAt failed");
        }
    }

    /// `Bootstrap.browser` and the `browser:changed` payload.
    pub fn browser_integration(&self) -> BrowserIntegration {
        let contact = *lock(&self.handoff.contact);
        let paths = lock(&self.handoff.extension);
        BrowserIntegration {
            last_contact_at: contact.last(),
            connected: contact.connected(),
            extension_dirs: ExtensionDirs {
                chromium: shown(paths.chromium.as_ref()),
                firefox: shown(paths.firefox.as_ref()),
            },
        }
    }

    /// Set once at startup (blocking file check); `extensionDirs` is never persisted.
    pub fn set_exe_dir(&self, exe_dir: PathBuf) {
        let chromium = extension_dir(&exe_dir, ExtensionBrowser::Chromium);
        let firefox = extension_dir(&exe_dir, ExtensionBrowser::Firefox);
        *lock(&self.handoff.extension) = ExtensionPaths {
            exe_dir: Some(exe_dir),
            chromium,
            firefox,
        };
    }

    /// `Bootstrap.handoffs`: pending offers, oldest first.
    pub fn handoffs(&self) -> Vec<HandoffOffer> {
        lock(&self.handoff.book).offers()
    }

    /// Cancel in the dialog: offer, ctx and every token probed with it go; unknown id → Ok.
    pub fn handoff_discard(&self, req: HandoffIdReq) -> Result<(), AppError> {
        self.handoff_end(&req.id);
        Ok(())
    }

    /// Consumed by `download_add` or discarded: tombstoned, no `app:handoff-expired`.
    pub(crate) fn handoff_end(&self, id: &str) {
        if lock(&self.handoff.book).end(id, Instant::now()) {
            self.http.forget_handoff(id);
        }
    }

    /// `link_probe {handoffId}`: the ctx only when `url` is exactly the offer's URL (an edited link
    /// gets no cookies). Unknown or ended id → `not_found`.
    pub(crate) fn handoff_ctx_for(
        &self,
        id: &str,
        url: &str,
    ) -> Result<Option<Arc<HandoffCtx>>, AppError> {
        let book = lock(&self.handoff.book);
        let (offer_url, ctx) = book.lookup(id).ok_or(ErrorCode::NotFound)?;
        Ok(ctx.filter(|_| offer_url == url))
    }

    /// TTL sweep: drops offers 30 min after arrival with their ctx and tokens, then `connected`.
    pub fn handoff_sweep(&self, now: HandoffNow) {
        let expired = lock(&self.handoff.book).expire(now.instant);
        for id in expired {
            self.http.forget_handoff(&id);
            self.emit(EngineEvent::HandoffExpired(HandoffIdReq { id }));
        }
        if lock(&self.handoff.contact).refresh(now.ms) {
            self.emit(EngineEvent::BrowserChanged(self.browser_integration()));
        }
    }

    /// Opens `<exe dir>\extension\<browser>` via the shell, re-checked with the startup function;
    /// gone (or never there) → `file_missing`.
    pub async fn extension_open_folder(&self, req: ExtensionFolderReq) -> Result<(), AppError> {
        let exe_dir = lock(&self.handoff.extension).exe_dir.clone();
        let exe_dir = exe_dir.ok_or(ErrorCode::FileMissing)?;
        let shell = self.platform.shell.clone();
        run_blocking(move || match extension_dir(&exe_dir, req.browser) {
            Some(dir) => shell.open(&dir).map(Ok),
            None => Ok(Err(AppError::new(ErrorCode::FileMissing))),
        })
        .await?
    }
}
