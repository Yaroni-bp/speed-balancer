//! L10 traffic statistics (ARCHITECTURE §16.5): per-channel baseline over the ledger, 60 s sampling,
//! `usage.json`, `stats_history`, `stats_clear`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sb_core::api::{AppError, ChannelHealth, ErrorCode, StatsHistoryReq, UsageHistory};
use sb_core::schedule::LocalDate;
use sb_core::usage::{Added, Baseline, Live, LiveChannel, MAX_CHANNELS, UsageBook};
use tokio::sync::MutexGuard;
use tokio::time::MissedTickBehavior;

use crate::engine::Engine;

/// Sample + flush period; at most this much counted traffic is lost on a crash.
const SAMPLE_EVERY: Duration = Duration::from_secs(60);

/// Book, baseline and store state, all behind the one service mutex.
#[derive(Debug, Default)]
struct UsageState {
    book: UsageBook,
    /// Empty at engine start, like the ledger, so a restart never counts a byte twice.
    baseline: Baseline,
    /// usage.json read (lazily on first use, so an early sample is never overwritten by the load).
    loaded: bool,
    /// The book changed since the last write.
    dirty: bool,
}

/// Engine handle of the statistics book, baseline and store state.
#[derive(Debug, Default)]
pub struct UsageService {
    state: tokio::sync::Mutex<UsageState>,
    /// The "book full" warning is logged once per run.
    warned_full: AtomicBool,
}

/// Started once by `Engine::start`: loads usage.json, then samples and flushes every 60 s.
pub(crate) async fn run_ticker(engine: Arc<Engine>) {
    let mut tick = tokio::time::interval(SAMPLE_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        engine.usage_tick().await;
    }
}

impl Engine {
    fn usage_today(&self) -> LocalDate {
        self.platform.clock.now_local().date
    }

    /// The service state, with usage.json loaded and pruned on first use.
    async fn usage_state(&self) -> MutexGuard<'_, UsageState> {
        let mut st = self.usage.state.lock().await;
        if !st.loaded {
            // An unreadable file loads empty and stays frozen in the store until `stats_clear`.
            st.book = self.store.load_usage().await.found().unwrap_or_default();
            st.book.prune(self.usage_today());
            st.loaded = true;
        }
        st
    }

    /// Ledger growth since the last sample goes to today's local date; names follow the registry.
    fn usage_sample(&self, st: &mut UsageState) {
        let today = self.usage_today();
        for (id, bytes) in st.baseline.advance(self.ledger.snapshot()) {
            match st.book.add(&id, today, bytes) {
                Added::Counted => st.dirty = true,
                Added::Full => self.usage_warn_full(),
                Added::Nothing => {}
            }
        }
        let reg = self.channels.registry();
        for entry in reg.entries() {
            st.dirty |= st.book.set_name(&entry.channel.id, &entry.channel.name);
        }
    }

    fn usage_warn_full(&self) {
        if !self.usage.warned_full.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                max = MAX_CHANNELS,
                "statistics full: a new channel is not recorded"
            );
        }
    }

    /// Prunes and writes usage.json when the book changed; a failure is retried at the next flush.
    async fn usage_flush(&self, st: &mut UsageState) {
        if !st.dirty || self.store.usage_frozen() {
            return;
        }
        st.book.prune(self.usage_today());
        match self.store.save_usage(&st.book).await {
            Ok(()) => st.dirty = false,
            Err(e) => tracing::warn!(error = %e, "saving usage.json failed"),
        }
    }

    /// One sample then a flush: the 60 s tick and quit.
    pub(crate) async fn usage_tick(&self) {
        let mut st = self.usage_state().await;
        self.usage_sample(&mut st);
        self.usage_flush(&mut st).await;
    }

    /// Connected channels in list order plus every stored colour slot (copied out of the registry lock).
    fn usage_live(&self) -> Live {
        let reg = self.channels.registry();
        let channels = reg
            .entries()
            .filter(|e| e.channel.health != ChannelHealth::Disconnected)
            .map(|e| LiveChannel {
                id: e.channel.id.clone(),
                name: e.channel.name.clone(),
                color_index: e.channel.color_index,
            })
            .collect();
        let slots = reg
            .prefs()
            .channels
            .iter()
            .map(|(id, prefs)| (id.clone(), prefs.color_index))
            .collect();
        Live { channels, slots }
    }

    /// FR-065/066: samples first (no flush), then builds the range view.
    pub async fn stats_history(&self, req: StatsHistoryReq) -> Result<UsageHistory, AppError> {
        let mut st = self.usage_state().await;
        self.usage_sample(&mut st);
        let live = self.usage_live();
        Ok(st.book.history(req.range, self.usage_today(), &live))
    }

    /// FR-067: deletes usage.json, empties the book and re-baselines to the ledger now. Caps,
    /// channels.json, the ledger and cap stops are never touched. A failed delete changes nothing.
    pub async fn stats_clear(&self) -> Result<(), AppError> {
        let mut st = self.usage.state.lock().await;
        if let Err(e) = self.store.remove_usage().await {
            tracing::warn!(error = %e, "deleting usage.json failed");
            return Err(AppError::new(ErrorCode::Internal));
        }
        *st = UsageState {
            baseline: Baseline::at(self.ledger.snapshot()),
            loaded: true,
            ..UsageState::default()
        };
        tracing::info!("statistics cleared");
        Ok(())
    }

    /// The ticker's 60 s sample + flush, now (tests drive the fake clock instead of the ticker).
    #[cfg(any(test, feature = "testkit"))]
    pub async fn testkit_usage_tick(&self) {
        self.usage_tick().await;
    }

    /// `(rx, tx)` the ledger holds for a channel since the engine started.
    #[cfg(any(test, feature = "testkit"))]
    pub fn testkit_ledger_rx_tx(&self, channel: &str) -> (u64, u64) {
        self.ledger.rx_tx(channel)
    }
}
