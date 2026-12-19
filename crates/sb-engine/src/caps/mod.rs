//! L04 data caps (ARCHITECTURE §16.3): counters fed only by the ledger, period resets, `caps.json`
//! (every 60 s, on each edit and on quit), the 90 % toast and the cap commands.

mod state;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sb_core::api::{AppError, Channel, ChannelCapReq, ChannelId, ChannelIdReq, ErrorCode};
use sb_core::schedule::{LocalDate, LocalDateTime};

pub use state::CapUsage;
pub(crate) use state::{CapsState, Eval, Now};

use crate::channels::Registry;
use crate::engine::Engine;
use crate::net::lock;
use crate::platform::{EngineEvent, LocalClock};
use crate::store::{CapPref, ChannelsFile, Store};

/// Counters take in ledger bytes this often (and at once when a channel crosses its cap).
const TICK: Duration = Duration::from_secs(1);
/// `channels:changed` with moving usage at most this often (edges go at once).
const PUBLISH_EVERY: Duration = Duration::from_secs(5);
/// NFR: at most one minute of counted bytes is lost on a crash.
const SAVE_EVERY: Duration = Duration::from_secs(60);

/// A 90 % toast (FR-059); the native one shows only while the window is hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapToast {
    pub channel: String,
    pub used_bytes: u64,
    pub cap_bytes: u64,
    /// Local date of the next reset.
    pub resets_on: LocalDate,
}

/// Engine handle of the cap counters.
#[derive(Debug, Default)]
pub struct Caps {
    state: Mutex<CapsState>,
    last_publish: Mutex<Option<Instant>>,
    /// One caps.json write at a time, newest snapshot last.
    save: tokio::sync::Mutex<()>,
}

impl Caps {
    fn state(&self) -> MutexGuard<'_, CapsState> {
        lock(&self.state)
    }

    fn publish_due(&self) -> bool {
        lock(&self.last_publish).is_none_or(|at| at.elapsed() >= PUBLISH_EVERY)
    }

    fn mark_published(&self) {
        *lock(&self.last_publish) = Some(Instant::now());
    }
}

/// What the store gave at launch: channel prefs, the caps, and the ids M1 turns `Invalid`.
pub(crate) struct Launch {
    pub prefs: ChannelsFile,
    pub caps: Caps,
    pub lost_caps: Vec<ChannelId>,
}

/// Loads channels.json and caps.json together, so a lost channels.json can't drop a cap (M1).
pub(crate) async fn load(store: &Store, clock: &dyn LocalClock) -> Launch {
    let channels = store.load_channels_status().await;
    let prefs_lost = channels.lost();
    let prefs = channels.found().unwrap_or_default();
    let today = clock.now_local().date;
    let (state, lost_caps) = CapsState::load(store.load_caps().await, &prefs, prefs_lost, today);
    if !lost_caps.is_empty() {
        tracing::warn!(
            caps = lost_caps.len(),
            "channels.json lost: stored caps count as reached"
        );
    }
    let caps = Caps {
        state: Mutex::new(state),
        ..Caps::default()
    };
    Launch {
        prefs,
        caps,
        lost_caps,
    }
}

/// Evaluates every `TICK` or on a ledger edge; saves caps.json every `SAVE_EVERY`.
pub(crate) async fn run_ticker(engine: Arc<Engine>) {
    let mut last_save = Instant::now();
    loop {
        engine.caps_step(false).await;
        if last_save.elapsed() >= SAVE_EVERY {
            engine.caps_flush().await;
            last_save = Instant::now();
        }
        tokio::select! {
            () = tokio::time::sleep(TICK) => {}
            () = engine.ledger.edge() => {}
        }
    }
}

/// Which user edit a cap command makes.
#[derive(Debug, Clone, Copy)]
enum CapCmd {
    Set(CapPref),
    Reset,
}

/// Capped ids as the registry shows them now vs. after `eval` (a flip publishes at once).
fn reached_ids(usage: &std::collections::BTreeMap<ChannelId, CapUsage>) -> BTreeSet<&ChannelId> {
    usage
        .iter()
        .filter(|(_, u)| u.reached)
        .map(|(id, _)| id)
        .collect()
}

fn toasts(reg: &Registry, eval: &Eval, today: LocalDate) -> Vec<CapToast> {
    eval.warnings
        .iter()
        .filter_map(|id| {
            let CapPref::Set(setting) = reg.cap_pref(id)? else {
                return None;
            };
            let channel = reg.entries().find(|e| &e.channel.id == id)?;
            tracing::info!(channel = %id, level = "warn", "cap at 90 %");
            Some(CapToast {
                channel: channel.channel.name.clone(),
                used_bytes: eval.usage.get(id).map_or(0, |u| u.used),
                cap_bytes: setting.cap_bytes,
                resets_on: sb_core::caps::next_reset(setting.reset_day, today),
            })
        })
        .collect()
}

impl Engine {
    /// Runs `f` with today's local date, the ledger and the local-midnight conversion.
    fn caps_now<R>(&self, f: impl FnOnce(&Now<'_>) -> R) -> R {
        let clock = self.platform.clock.as_ref();
        let to_ms = |d: LocalDate| clock.to_epoch_ms(LocalDateTime::on(d, 0));
        let now = Now {
            ledger: &self.ledger,
            today: clock.now_local().date,
            to_ms: &to_ms,
        };
        f(&now)
    }

    /// One evaluation under registry → caps (ledger stops set inside); `(published, toasts)`.
    fn caps_evaluate(&self, force: bool) -> (bool, Vec<CapToast>) {
        self.caps_now(|now| {
            let mut reg = self.channels.registry();
            let eval = self.caps.state().evaluate(reg.prefs(), now);
            self.apply_eval(&mut reg, eval, (now.today, force))
        })
    }

    /// One evaluation into the ledger stops, the toasts and (on an edge, a roll, a toast, `force`
    /// or the publish interval) the registry's published usage; `(published, toasts)`.
    fn apply_eval(
        &self,
        reg: &mut Registry,
        eval: Eval,
        (today, force): (LocalDate, bool),
    ) -> (bool, Vec<CapToast>) {
        self.ledger.set_stops(&eval.stops);
        let toasts = toasts(reg, &eval, today);
        let flipped = reached_ids(reg.cap_usage()) != reached_ids(&eval.usage)
            || reg.cap_usage().len() != eval.usage.len();
        let publish = force
            || flipped
            || eval.rolled
            || !toasts.is_empty()
            || (eval.moved && self.caps.publish_due());
        if publish {
            reg.set_cap_usage(eval.usage);
            self.caps.mark_published();
        }
        (publish, toasts)
    }

    /// Helper bytes in, counters evaluated, then `channels:changed`, toasts and dataCap holds.
    pub(crate) async fn caps_step(&self, force: bool) {
        self.feed_helper_bytes();
        let (published, toasts) = self.caps_evaluate(force);
        if published {
            self.emit_channels();
        }
        self.emit_cap_toasts(toasts);
        self.apply_cap_holds().await;
    }

    fn emit_cap_toasts(&self, toasts: Vec<CapToast>) {
        for toast in toasts {
            self.emit(EngineEvent::CapWarning(toast));
        }
    }

    /// Writes caps.json when a counter changed since the last write; a failure is retried later.
    pub(crate) async fn caps_flush(&self) {
        let _one = self.caps.save.lock().await;
        let Some(file) = self.caps.state().take_snapshot() else {
            return;
        };
        if let Err(e) = self.store.save_caps(&file).await {
            tracing::warn!(error = %e, "saving caps.json failed");
            self.caps.state().mark_dirty();
        }
    }

    /// Quit: take in the last bytes and write caps.json.
    pub(crate) async fn caps_quit(&self) {
        self.feed_helper_bytes();
        let _ = self.caps_evaluate(false);
        self.caps_flush().await;
    }

    /// FR-057: set, replace or remove a cap (from `Invalid` too, D32).
    pub async fn channel_set_cap(&self, req: ChannelCapReq) -> Result<Channel, AppError> {
        if let Some(setting) = &req.cap {
            sb_core::caps::validate_setting(setting)?;
        }
        let next = req.cap.map_or(CapPref::Off, CapPref::Set);
        self.cap_command(&req.id, CapCmd::Set(next)).await
    }

    /// FR-060 "Reset now": usage 0 on a set cap; an `Invalid` cap is removed; no cap → `invalid_state`.
    pub async fn channel_cap_reset(&self, req: ChannelIdReq) -> Result<Channel, AppError> {
        self.cap_command(&req.id, CapCmd::Reset).await
    }

    async fn cap_command(&self, id: &str, cmd: CapCmd) -> Result<Channel, AppError> {
        let written = self.write_channels(|reg| self.cap_edit(reg, id, cmd)).await;
        let (channel, toasts) = written.value?;
        written.saved?;
        self.caps_flush().await;
        self.emit_channels();
        self.emit_cap_toasts(toasts);
        self.apply_cap_holds().await;
        Ok(channel)
    }

    /// The edit inside the channels.json writer: setting, counter and published usage together.
    fn cap_edit(
        &self,
        reg: &mut Registry,
        id: &str,
        cmd: CapCmd,
    ) -> Result<(Channel, Vec<CapToast>), AppError> {
        let prev = reg.cap_pref(id).ok_or(AppError::new(ErrorCode::NotFound))?;
        self.caps_now(|now| {
            let mut caps = self.caps.state();
            let next = match (cmd, prev) {
                (CapCmd::Reset, CapPref::Off) => {
                    return Err(AppError::new(ErrorCode::InvalidState));
                }
                (CapCmd::Reset, CapPref::Set(setting)) => {
                    caps.reset(id, &setting, now);
                    prev
                }
                (CapCmd::Reset, CapPref::Invalid) => CapPref::Off,
                (CapCmd::Set(next), _) => next,
            };
            if !matches!((cmd, next), (CapCmd::Reset, CapPref::Set(_))) {
                caps.apply_setting(id, (prev, next), now);
            }
            reg.set_cap(id, next);
            let eval = caps.evaluate(reg.prefs(), now);
            let (_, toasts) = self.apply_eval(reg, eval, (now.today, true));
            tracing::info!(channel = %id, reset = matches!(cmd, CapCmd::Reset), "cap edited");
            let channel = reg
                .entries()
                .find(|e| e.channel.id == id)
                .map(|e| e.channel.clone());
            Ok((channel.ok_or(AppError::new(ErrorCode::NotFound))?, toasts))
        })
    }

    /// One evaluation now, always published (tests drive the fake clock instead of the ticker).
    #[cfg(any(test, feature = "testkit"))]
    pub async fn testkit_caps_tick(&self) {
        self.caps_step(true).await;
    }

    /// The ticker's 60 s caps.json write, now.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn testkit_caps_save(&self) {
        self.caps_flush().await;
    }

    /// Bytes the ledger holds for a channel (both directions).
    #[cfg(any(test, feature = "testkit"))]
    pub fn testkit_ledger_total(&self, channel: &str) -> u64 {
        self.ledger.total(channel)
    }

    /// Feeds the ledger directly (stands in for traffic of any source).
    #[cfg(any(test, feature = "testkit"))]
    pub fn testkit_ledger_record(&self, channel: &str, rx: u64, tx: u64) -> bool {
        self.ledger.record(channel, rx, tx)
    }
}
