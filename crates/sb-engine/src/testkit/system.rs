//! Recording `Shell`, `SystemMode` (scripted answers) and `EventSink`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sb_core::api::{Balancing, ErrorCode};
use sb_core::exclusions::ExclusionKey;
use sb_core::ipc::{ChannelBytes, ChannelSpec};

use crate::error::EngineError;
use crate::net::lock;
use crate::platform::{
    BoxFuture, EngineEvent, EventSink, LeftoverStatus, Shell, StartSpec, SystemMode,
};

const POLL: Duration = Duration::from_millis(20);

/// Records opened paths and Mark-of-the-Web calls.
#[derive(Debug, Default)]
pub struct FakeShell {
    opened: Mutex<Vec<PathBuf>>,
    marked: Mutex<Vec<PathBuf>>,
}

impl FakeShell {
    pub fn opened(&self) -> Vec<PathBuf> {
        lock(&self.opened).clone()
    }

    pub fn marked(&self) -> Vec<PathBuf> {
        lock(&self.marked).clone()
    }
}

impl Shell for FakeShell {
    fn open(&self, path: &Path) -> io::Result<()> {
        lock(&self.opened).push(path.to_owned());
        Ok(())
    }

    fn mark_of_the_web(&self, path: &Path) -> io::Result<()> {
        lock(&self.marked).push(path.to_owned());
        Ok(())
    }
}

/// Recording `SystemMode` with scripted answers.
#[derive(Debug)]
pub struct FakeSystem {
    calls: Mutex<Vec<String>>,
    leftover: Mutex<LeftoverStatus>,
    fail_start: Mutex<Option<ErrorCode>>,
    restored: Mutex<bool>,
    fail_restore: Mutex<Option<ErrorCode>>,
    start_delay: Mutex<Duration>,
    stop_delay: Mutex<Duration>,
    starts: Mutex<Vec<StartSpec>>,
    updates: Mutex<Vec<Vec<ChannelSpec>>>,
    exclusions: Mutex<Vec<Vec<ExclusionKey>>>,
    channel_bytes: Mutex<Vec<ChannelBytes>>,
}

impl Default for FakeSystem {
    fn default() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            leftover: Mutex::new(LeftoverStatus::Clean),
            fail_start: Mutex::new(None),
            restored: Mutex::new(true),
            fail_restore: Mutex::new(None),
            start_delay: Mutex::new(Duration::ZERO),
            stop_delay: Mutex::new(Duration::ZERO),
            starts: Mutex::new(Vec::new()),
            updates: Mutex::new(Vec::new()),
            exclusions: Mutex::new(Vec::new()),
            channel_bytes: Mutex::new(Vec::new()),
        }
    }
}

impl FakeSystem {
    /// Method names in call order (`start`, `update`, `set_balancing`, `stop`, `leftover_check`, `restore`).
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    pub fn set_leftover(&self, status: LeftoverStatus) {
        *lock(&self.leftover) = status;
    }

    /// `start` fails with this code (e.g. `elevation_declined`); `None` = succeeds.
    pub fn set_fail_start(&self, code: Option<ErrorCode>) {
        *lock(&self.fail_start) = code;
    }

    pub fn set_restore_result(&self, restored: bool) {
        *lock(&self.restored) = restored;
    }

    /// `restore` fails with this code (e.g. `elevation_declined`); `None` = succeeds.
    pub fn set_fail_restore(&self, code: Option<ErrorCode>) {
        *lock(&self.fail_restore) = code;
    }

    /// `start` answers after this delay (the UAC prompt and helper launch).
    pub fn set_start_delay(&self, delay: Duration) {
        *lock(&self.start_delay) = delay;
    }

    /// `stop` answers after this delay (a hanging helper).
    pub fn set_stop_delay(&self, delay: Duration) {
        *lock(&self.stop_delay) = delay;
    }

    /// Every `start` spec in call order.
    pub fn starts(&self) -> Vec<StartSpec> {
        lock(&self.starts).clone()
    }

    /// Every `update` channel set in call order.
    pub fn updates(&self) -> Vec<Vec<ChannelSpec>> {
        lock(&self.updates).clone()
    }

    /// Every `set_exclusions` key set in call order.
    pub fn exclusion_sets(&self) -> Vec<Vec<ExclusionKey>> {
        lock(&self.exclusions).clone()
    }

    /// What `channel_bytes` returns (the latest pong); cleared by `start` like the real link.
    pub fn set_channel_bytes(&self, bytes: Vec<ChannelBytes>) {
        *lock(&self.channel_bytes) = bytes;
    }

    fn record(&self, call: &str) {
        lock(&self.calls).push(call.to_owned());
    }
}

fn scripted(code: Option<ErrorCode>) -> Result<(), EngineError> {
    code.map_or(Ok(()), |c| Err(EngineError::Code(c)))
}

impl SystemMode for FakeSystem {
    fn start(&self, spec: StartSpec) -> BoxFuture<'_, Result<(), EngineError>> {
        self.record("start");
        lock(&self.starts).push(spec);
        lock(&self.channel_bytes).clear();
        let result = scripted(*lock(&self.fail_start));
        let delay = *lock(&self.start_delay);
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            result
        })
    }

    fn update(&self, channels: Vec<ChannelSpec>) -> BoxFuture<'_, Result<(), EngineError>> {
        self.record("update");
        lock(&self.updates).push(channels);
        Box::pin(async { Ok(()) })
    }

    fn set_balancing(&self, _balancing: Balancing) -> BoxFuture<'_, Result<(), EngineError>> {
        self.record("set_balancing");
        Box::pin(async { Ok(()) })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), EngineError>> {
        self.record("stop");
        let delay = *lock(&self.stop_delay);
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            Ok(())
        })
    }

    fn leftover_check(&self) -> BoxFuture<'_, LeftoverStatus> {
        self.record("leftover_check");
        let status = *lock(&self.leftover);
        Box::pin(async move { status })
    }

    fn restore(&self) -> BoxFuture<'_, Result<bool, EngineError>> {
        self.record("restore");
        let restored = *lock(&self.restored);
        let result = scripted(*lock(&self.fail_restore)).map(|()| restored);
        Box::pin(async move { result })
    }

    fn set_exclusions(&self, keys: Vec<ExclusionKey>) -> BoxFuture<'_, Result<(), EngineError>> {
        self.record("set_exclusions");
        lock(&self.exclusions).push(keys);
        Box::pin(async { Ok(()) })
    }

    fn channel_bytes(&self) -> Vec<ChannelBytes> {
        lock(&self.channel_bytes).clone()
    }
}

/// Keeps every event with its arrival time.
#[derive(Debug, Default)]
pub struct RecordingSink {
    events: Mutex<Vec<(Instant, EngineEvent)>>,
}

impl RecordingSink {
    pub fn events(&self) -> Vec<(Instant, EngineEvent)> {
        lock(&self.events).clone()
    }

    /// Polls until an event (old or new) matches, or `timeout` passes.
    pub async fn wait_for(
        &self,
        timeout: Duration,
        pred: impl Fn(&EngineEvent) -> bool,
    ) -> Option<EngineEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            let found = lock(&self.events)
                .iter()
                .rev()
                .find(|(_, e)| pred(e))
                .map(|(_, e)| e.clone());
            if found.is_some() || Instant::now() >= deadline {
                return found;
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: EngineEvent) {
        lock(&self.events).push((Instant::now(), event));
    }
}
