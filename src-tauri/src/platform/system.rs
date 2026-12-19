//! `SystemMode` via winnet: UAC launch of `sb-helper.exe`, the pipe session, the read-only leftover
//! check and the user's elevated restore. The engine calls `start`/`restore` only from the UI commands.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sb_core::api::{Balancing, ErrorCode};
use sb_core::exclusions::ExclusionKey;
use sb_core::ipc::{ChannelBytes, ChannelSpec};
use sb_engine::platform::{BoxFuture, LeftoverStatus, StartSpec, SystemMode};
use sb_engine::{Engine, EngineError};
use tokio::time::Instant;
use winnet::elevate::{ChildHandle, ElevateError, HelperCommand, RunArgs};
use winnet::{leftovers, pipe_client};

use super::helper_link::{self, BytesSlot, Cmd, EngineSlot, Link, Pipe, failed};

/// A previous helper (after `helper_lost`/`error`) gets this long to restore and exit before a relaunch.
const OLD_HELPER_WAIT: Duration = Duration::from_secs(10);
/// `sb-helper restore` undoes leftovers and exits; it never waits for a client.
const RESTORE_WAIT: Duration = Duration::from_secs(60);
const EXIT_POLL: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct WinSystem {
    engine: EngineSlot,
    link: tokio::sync::Mutex<Option<Link>>,
    /// The last launched helper process; its handle pins the PID until it has exited.
    last_child: Mutex<Option<Arc<ChildHandle>>>,
    /// `channelBytes` of the current session's latest pong.
    channel_bytes: BytesSlot,
}

fn join_error<E>(_: E) -> EngineError {
    EngineError::Internal("blocking task failed")
}

/// Exit code of a helper that ended before its work was done → fixed `AppError`.
fn exit_error(code: u32) -> EngineError {
    EngineError::App(winnet::elevate::exit_error(code))
}

/// Waits until the process exits; `None` when it is still running after `wait`.
async fn wait_exit(child: &ChildHandle, wait: Duration) -> Option<u32> {
    let deadline = Some(Instant::now() + wait);
    child.exited(EXIT_POLL, deadline).await.ok().flatten()
}

/// One UAC prompt (blocks until it is answered, so off the runtime). Declined → `elevation_declined`.
async fn elevate(cmd: HelperCommand, session_id: &str) -> Result<Arc<ChildHandle>, EngineError> {
    let launched = tokio::task::spawn_blocking(move || winnet::elevate::run_helper(&cmd))
        .await
        .map_err(join_error)?;
    match launched {
        Ok(child) => Ok(Arc::new(child)),
        Err(e) => {
            let declined = matches!(e, ElevateError::Declined);
            tracing::warn!(%session_id, declined, "helper elevation failed");
            Err(EngineError::App(e.into()))
        }
    }
}

impl WinSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives the pipe actor a way to report a lost helper (`Engine::on_helper_lost`).
    pub fn attach(&self, engine: &Arc<Engine>) {
        let _ = self.engine.set(Arc::downgrade(engine));
    }

    /// Ends a leftover link and waits for the old helper to exit, so two helpers never overlap.
    async fn retire_old_helper(&self) -> Result<(), EngineError> {
        drop(self.link.lock().await.take());
        let Some(old) = self.last_child() else {
            return Ok(());
        };
        match wait_exit(&old, OLD_HELPER_WAIT).await {
            Some(_) => Ok(()),
            None => Err(failed("previous_helper_running")),
        }
    }

    fn last_child(&self) -> Option<Arc<ChildHandle>> {
        self.last_child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A live helper makes the leftover check report `Clean`; after a failure it is usually still
    /// restoring, so give it time to finish (or exit 12 with its snapshot) first.
    async fn await_last_helper(&self) {
        if let Some(child) = self.last_child() {
            wait_exit(&child, OLD_HELPER_WAIT).await;
        }
    }

    async fn start_session(&self, spec: StartSpec) -> Result<(), EngineError> {
        let session_id = spec.session_id.clone();
        tracing::info!(%session_id, "system-wide start requested");
        self.retire_old_helper().await?;
        let args = RunArgs::new(&session_id).map_err(|e| EngineError::App(e.into()))?;
        let token = args.token().clone();
        let child = elevate(HelperCommand::Run(args.clone()), &session_id).await?;
        *self
            .last_child
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(child.clone());
        let conn = match pipe_client::connect(&args, &child).await {
            Ok(conn) => conn,
            Err(pipe_client::PipeError::HelperExited(code)) => {
                tracing::warn!(%session_id, code, "helper exited before the pipe connected");
                return Err(exit_error(code));
            }
            Err(e) => {
                // The helper may still be running: its exit code is logged whenever it ends.
                tokio::spawn(helper_link::log_exit(child, session_id));
                return Err(EngineError::App(e.into()));
            }
        };
        let pipe = Pipe::new(conn, child, session_id.clone());
        // Counters are cumulative per helper session: nothing from the previous one may carry over.
        self.channel_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let slots = (self.engine.clone(), self.channel_bytes.clone());
        let link = helper_link::open(pipe, token, &spec, slots).await?;
        *self.link.lock().await = Some(link);
        tracing::info!(%session_id, "system-wide active");
        Ok(())
    }

    async fn request(&self, cmd: Cmd) -> Result<(), EngineError> {
        match self.link.lock().await.as_ref() {
            Some(link) => link.request(cmd).await,
            None => Err(ErrorCode::HelperLost.into()),
        }
    }

    /// Cancel-safe: the link leaves the slot first; if this future is dropped, the dropped link
    /// closes the pipe and the helper's watchdog restores the network.
    async fn stop_session(&self) -> Result<(), EngineError> {
        let link = self.link.lock().await.take();
        match link {
            Some(link) => link.request(Cmd::Stop).await,
            None => Ok(()),
        }
    }

    async fn restore_now(&self) -> Result<bool, EngineError> {
        tracing::info!("network restore requested");
        let had_snapshot =
            tokio::task::spawn_blocking(|| leftovers::read_snapshot().ok().flatten())
                .await
                .map_err(join_error)?
                .is_some();
        let child = elevate(HelperCommand::Restore, "-").await?;
        match wait_exit(&child, RESTORE_WAIT).await {
            Some(0) => Ok(had_snapshot),
            Some(code) => {
                tracing::warn!(code, "helper restore failed");
                Err(exit_error(code))
            }
            None => Err(failed("restore_timeout")),
        }
    }
}

/// The final start failure with the session id (SECURITY C6); fixed codes and params only, never OS text.
fn log_start_failure(session_id: &str, err: &EngineError) {
    const MSG: &str = "system-wide start failed";
    match err {
        EngineError::HelperFailed(reason) => {
            tracing::warn!(%session_id, reason = reason.as_str(), "{MSG}");
        }
        EngineError::App(app) => {
            tracing::warn!(%session_id, code = ?app.code, params = ?app.params, "{MSG}");
        }
        EngineError::Code(code) => tracing::warn!(%session_id, ?code, "{MSG}"),
        _ => tracing::warn!(%session_id, "{MSG}"),
    }
}

/// Read-only (ARCHITECTURE §5): snapshot left by a helper that is gone → what is still changed.
fn leftover_status() -> LeftoverStatus {
    let snapshot = match leftovers::read_snapshot() {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return LeftoverStatus::Clean,
        Err(e) => {
            tracing::warn!(kind = ?e.kind(), "crash snapshot unreadable");
            return LeftoverStatus::Clean;
        }
    };
    if leftovers::helper_alive(&snapshot) {
        return LeftoverStatus::Clean;
    }
    match leftovers::check(&snapshot) {
        Ok(left) if left.is_empty() => LeftoverStatus::NothingLeft,
        Ok(_) => LeftoverStatus::RestoreNeeded,
        // Unknown state: offer the Restore button rather than claim the network is fine.
        Err(e) => {
            tracing::warn!(kind = ?e.kind(), "leftover check failed");
            LeftoverStatus::RestoreNeeded
        }
    }
}

impl SystemMode for WinSystem {
    fn start(&self, spec: StartSpec) -> BoxFuture<'_, Result<(), EngineError>> {
        Box::pin(async move {
            let session_id = spec.session_id.clone();
            let result = self.start_session(spec).await;
            if let Err(err) = &result {
                log_start_failure(&session_id, err);
            }
            result
        })
    }

    fn update(&self, channels: Vec<ChannelSpec>) -> BoxFuture<'_, Result<(), EngineError>> {
        Box::pin(self.request(Cmd::Update(channels)))
    }

    fn set_balancing(&self, balancing: Balancing) -> BoxFuture<'_, Result<(), EngineError>> {
        Box::pin(self.request(Cmd::SetBalancing(balancing)))
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), EngineError>> {
        Box::pin(self.stop_session())
    }

    fn leftover_check(&self) -> BoxFuture<'_, LeftoverStatus> {
        Box::pin(async {
            self.await_last_helper().await;
            tokio::task::spawn_blocking(leftover_status)
                .await
                .unwrap_or(LeftoverStatus::Clean)
        })
    }

    fn restore(&self) -> BoxFuture<'_, Result<bool, EngineError>> {
        Box::pin(self.restore_now())
    }

    fn set_exclusions(&self, keys: Vec<ExclusionKey>) -> BoxFuture<'_, Result<(), EngineError>> {
        Box::pin(self.request(Cmd::SetExclusions(keys)))
    }

    fn channel_bytes(&self) -> Vec<ChannelBytes> {
        self.channel_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
