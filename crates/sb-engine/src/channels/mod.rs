//! Channel registry, adapter monitor (FR-001), health checks (FR-002), selection (FR-003/004), same router (FR-005).

mod health;
mod public_ip;
mod registry;
mod registry_caps;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use sb_core::api::{AppError, Channel, ChannelId, ChannelRoleReq, ChannelSelectReq, ErrorCode};
use sb_core::channel::Eligibility;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub use public_ip::parse_trace;
pub use registry::{AdapterView, ChannelEntry, HealthOutcome, Registry, ScanDiff};
pub(crate) use registry_caps::cap_of;

use crate::engine::Engine;
use crate::error::EngineError;
use crate::net::client_for;
use crate::net::lock;
use crate::platform::{EngineEvent, NetPlatform};
use crate::store::ChannelsFile;

/// Registry plus one health task per present channel.
pub(crate) struct Channels {
    registry: Mutex<Registry>,
    health_tasks: Mutex<HashMap<ChannelId, JoinHandle<()>>>,
    /// Held across edit + snapshot + save of channels.json, so saves land in edit order (one writer).
    prefs_write: tokio::sync::Mutex<()>,
}

/// One registry edit through the channels.json writer.
pub(crate) struct ChannelsEdit<T> {
    pub value: T,
    /// The channel list (what `channels:changed` carries) differs from before the edit.
    pub list_changed: bool,
    pub saved: Result<(), EngineError>,
}

impl Channels {
    pub(crate) fn new(prefs: ChannelsFile) -> Self {
        Self {
            registry: Mutex::new(Registry::new(prefs)),
            health_tasks: Mutex::new(HashMap::new()),
            prefs_write: tokio::sync::Mutex::new(()),
        }
    }

    /// Short read/write access; never held across an await.
    pub(crate) fn registry(&self) -> MutexGuard<'_, Registry> {
        lock(&self.registry)
    }

    pub(crate) fn abort_all(&self) {
        for (_, task) in lock(&self.health_tasks).drain() {
            task.abort();
        }
    }
}

/// Rescans on every platform change signal and at least every `timing.rescan` (5 s fallback poll).
pub(crate) async fn run_monitor(engine: Arc<Engine>, mut watch: Option<mpsc::Receiver<()>>) {
    loop {
        rescan(&engine).await;
        let poll = tokio::time::sleep(engine.timing().rescan);
        let closed = match watch.as_mut() {
            Some(rx) => tokio::select! {
                signal = rx.recv() => signal.is_none(),
                () = poll => false,
            },
            None => {
                poll.await;
                false
            }
        };
        if closed {
            watch = None;
        }
    }
}

async fn rescan(engine: &Arc<Engine>) {
    let net = engine.platform.net.clone();
    let views = match tokio::task::spawn_blocking(move || adapter_views(net.as_ref())).await {
        Ok(Ok(views)) => views,
        Ok(Err(e)) => {
            tracing::warn!(kind = ?e.kind(), "adapter scan failed");
            return;
        }
        Err(_) => return,
    };
    let edit = engine.write_channels(|reg| reg.apply_scan(views)).await;
    let diff = edit.value;
    for id in diff.vanished {
        if let Some(task) = lock(&engine.channels.health_tasks).remove(&id) {
            task.abort();
        }
    }
    for id in diff.appeared {
        let task = tokio::spawn(run_health(engine.clone(), id.clone()));
        if let Some(old) = lock(&engine.channels.health_tasks).insert(id, task) {
            old.abort();
        }
    }
    if let Err(e) = edit.saved {
        tracing::warn!(error = %e, "saving channels.json failed");
    }
    if edit.list_changed {
        engine.emit_channels();
    }
}

/// Metered cost is asked only for adapters that can become channels.
fn adapter_views(net: &dyn NetPlatform) -> std::io::Result<Vec<AdapterView>> {
    let adapters = net.adapters()?;
    Ok(adapters
        .into_iter()
        .map(|a| {
            let view = AdapterView::new(a, false);
            let metered = view.kind.is_some() && net.metered(&view.adapter.id);
            AdapterView { metered, ..view }
        })
        .collect())
}

/// Probes every 15 s while healthy, every 4 s while down; aborted when the adapter vanishes.
async fn run_health(engine: Arc<Engine>, id: ChannelId) {
    let client = client_for(&engine.dialer, id.clone());
    loop {
        let started = tokio::time::Instant::now();
        let timing = engine.timing();
        let endpoints = &engine.config.health_endpoints;
        let outcome = health::probe(&client, endpoints, timing.health_timeout).await;
        let changed = {
            let mut reg = engine.channels.registry();
            let before = reg.list();
            reg.apply_health(&id, outcome);
            before != reg.list()
        };
        if changed {
            engine.emit_channels();
        }
        let wait = match outcome {
            HealthOutcome::Ok(_) => timing.health,
            _ => timing.health_down,
        };
        // Start-to-start, so the probe's own duration doesn't stretch the interval.
        tokio::time::sleep_until(started + wait).await;
    }
}

impl Engine {
    /// Every known channel, including disconnected ones (sorted by id).
    pub fn channels(&self) -> Vec<Channel> {
        self.channels.registry().list()
    }

    /// A VPN adapter is up (System-wide warning).
    pub fn vpn_active(&self) -> bool {
        self.channels.registry().vpn_active()
    }

    /// Selects or deselects a channel; the choice is saved per adapter GUID (survives restarts and re-plugs).
    pub async fn select_channel(&self, req: ChannelSelectReq) -> Result<Channel, AppError> {
        self.edit_channel(|reg| reg.select(&req.id, req.selected))
            .await
    }

    /// FR-055: main or backup, saved per adapter GUID. `channels:changed` here; the watcher then
    /// publishes `session:changed` and resends a running System-wide spec.
    pub async fn channel_set_role(&self, req: ChannelRoleReq) -> Result<Channel, AppError> {
        self.edit_channel(|reg| reg.set_role(&req.id, req.role))
            .await
    }

    /// The latest eligible set (one registry read).
    pub(crate) fn eligibility(&self) -> Eligibility {
        self.channels.registry().eligibility().clone()
    }

    /// The channels in the latest eligible set, read together with it.
    pub(crate) fn eligible_channels(&self) -> Vec<Channel> {
        let reg = self.channels.registry();
        let eligible = reg.eligibility();
        reg.entries()
            .filter(|e| eligible.contains(&e.channel.id))
            .map(|e| e.channel.clone())
            .collect()
    }

    /// The only channels.json writer: the edit, the snapshot and the save run under one lock; an
    /// unchanged file is not saved.
    pub(crate) async fn write_channels<T>(
        &self,
        edit: impl FnOnce(&mut Registry) -> T,
    ) -> ChannelsEdit<T> {
        let _write = self.channels.prefs_write.lock().await;
        let (value, list_changed, prefs) = {
            let mut reg = self.channels.registry();
            let (list, prefs) = (reg.list(), reg.prefs().clone());
            let value = edit(&mut reg);
            let after = (reg.prefs() != &prefs).then(|| reg.prefs().clone());
            (value, reg.list() != list, after)
        };
        let saved = match prefs {
            Some(prefs) => self.store.save_channels(&prefs).await,
            None => Ok(()),
        };
        ChannelsEdit {
            value,
            list_changed,
            saved,
        }
    }

    /// One user edit of a channel: unknown id → `not_found`; saved, then `channels:changed`.
    pub(crate) async fn edit_channel(
        &self,
        edit: impl FnOnce(&mut Registry) -> Option<Channel>,
    ) -> Result<Channel, AppError> {
        let written = self.write_channels(edit).await;
        let channel = written.value.ok_or(AppError::new(ErrorCode::NotFound))?;
        written.saved?;
        self.emit_channels();
        Ok(channel)
    }

    pub(crate) fn emit_channels(&self) {
        self.emit(EngineEvent::ChannelsChanged(self.channels()));
    }
}
