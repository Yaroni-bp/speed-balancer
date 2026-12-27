//! System-wide through `SystemMode`: channel specs, helper start/stop and `update` on channel changes
//! or on a weight drift (D28: weights from this session's own traffic, `flow::weights`). Data caps
//! (L04): `closeFlows` edges go ahead of structural changes (SEC-T052 M1/M2); `channelBytes` feed the ledger.
//! Exclusions (L06): `setExclusions` after `start` and on every list change, only while System-wide runs.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use sb_core::api::{AppError, ChannelId, ErrorCode};
use sb_core::flow::weights::WeightEstimator;
use sb_core::ipc::ChannelSpec;

use super::specs::{
    build_specs, cap_edge, cap_luids, healthy_count, held_back, same_set, spec_inputs, weights_of,
};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::ids;
use crate::platform::StartSpec;

const STOP_TIMEOUT_REASON: &str = "stop_timeout";

impl Engine {
    /// Elevated start (the only `SystemMode::start` call site); the claim already set `starting`.
    pub(super) async fn start_system(&self) -> Result<(), AppError> {
        let _op = self.session.op.lock().await;
        // `starting` is already claimed, so nothing opens the port again (FR-078).
        self.close_incoming().await;
        // Equal weights at every start: traffic from before this session never counts (D28).
        *self.session.weights() = WeightEstimator::new();
        self.ledger.reset_helper();
        let result = self.launch_helper().await;
        let specs = match result {
            Ok(specs) => specs,
            Err(err) => return Err(self.start_failed(err).await),
        };
        self.session.weights().mark_sent(Instant::now());
        {
            let mut core = self.session.core();
            core.start_now();
            core.set_running(healthy_count(&specs));
            core.sent_specs = specs;
        }
        self.send_exclusions().await;
        Ok(())
    }

    /// The whole key set; a rejected one leaves the helper on its previous set (one warn, count only).
    async fn send_exclusions(&self) {
        let keys = self.exclusion_keys();
        let count = keys.len();
        if let Err(e) = self.platform.system.set_exclusions(keys).await {
            tracing::warn!(count, error = %e, "helper setExclusions failed");
        }
    }

    /// Declined UAC or nothing to balance: the network was never touched, so plain `off`.
    /// Any other failure may have left changes behind: `error` plus the leftover check.
    async fn start_failed(&self, err: AppError) -> AppError {
        let untouched = matches!(
            err.code,
            ErrorCode::ElevationDeclined | ErrorCode::NoChannels
        );
        {
            let mut core = self.session.core();
            if untouched {
                core.set_off();
            } else {
                core.set_error(err.clone());
            }
        }
        self.publish();
        if !untouched {
            self.raise_leftover_notice().await;
        }
        err
    }

    async fn launch_helper(&self) -> Result<Vec<ChannelSpec>, AppError> {
        let channels = self.channel_specs()?;
        let spec = StartSpec {
            session_id: ids::uuid_v4()?,
            balancing: self.settings().balancing,
            channels: channels.clone(),
        };
        self.platform.system.start(spec).await?;
        Ok(channels)
    }

    /// `stop` → helper restores and exits; no answer within the stop timeout → `error`.
    pub(super) async fn stop_system(&self) -> Result<(), AppError> {
        let _op = self.session.op.lock().await;
        let result = self.stop_helper().await;
        {
            let mut core = self.session.core();
            match &result {
                Ok(()) => core.set_off(),
                Err(err) => core.set_error(err.clone()),
            }
        }
        if result.is_err() {
            self.publish();
            self.raise_leftover_notice().await;
        }
        result
    }

    /// Stop after a failed or lost helper: off either way; on a failure the leftover check decides
    /// whether the Restore banner is needed (qa/security-T010 F1).
    pub(super) async fn stop_system_best_effort(&self) {
        let _op = self.session.op.lock().await;
        if let Err(err) = self.stop_helper().await {
            tracing::warn!(code = ?err.code, "stop after helper error failed");
            self.raise_leftover_notice().await;
        }
    }

    async fn stop_helper(&self) -> Result<(), AppError> {
        let stop = self.platform.system.stop();
        match tokio::time::timeout(self.timing().helper_stop, stop).await {
            Ok(result) => result.map_err(AppError::from),
            Err(_) => Err(EngineError::HelperFailed(STOP_TIMEOUT_REASON.to_owned()).into()),
        }
    }

    /// Watcher step (caller holds `op`): `update` on a changed set or weight drift, then `paused`/`active`.
    pub(super) async fn sync_system(&self) {
        self.sync_system_at(Instant::now()).await;
    }

    /// The `paused`/`active` count comes from the same specs (eligible = `healthy`); no set → 0.
    async fn sync_system_at(&self, now: Instant) {
        let specs = self.channel_specs().ok();
        let eligible = specs.as_deref().map_or(0, healthy_count);
        if let Some(specs) = specs {
            let cap_luids = cap_luids(&self.channels.registry());
            self.send_update(specs, &cap_luids, now).await;
        }
        let mut core = self.session.core();
        if core.system_running() {
            core.set_running(eligible);
        }
    }

    async fn send_update(&self, specs: Vec<ChannelSpec>, cap_luids: &BTreeSet<u64>, now: Instant) {
        let (sent, held) = {
            let core = self.session.core();
            let held = held_back(core.rejected_specs.as_ref(), &specs, now);
            (core.sent_specs.clone(), held)
        };
        if held || !self.needs_update(&sent, &specs, now) {
            return;
        }
        if let Some(edge) = cap_edge(&sent, &specs, cap_luids)
            && !self.push_update(edge, &specs, now).await
        {
            return;
        }
        self.push_update(specs.clone(), &specs, now).await;
    }

    /// One `update`; on success it is the helper's set. A failure holds `target` (the full set)
    /// back for `RESEND_INTERVAL`.
    async fn push_update(
        &self,
        update: Vec<ChannelSpec>,
        target: &[ChannelSpec],
        now: Instant,
    ) -> bool {
        let result = self.platform.system.update(update.clone()).await;
        let mut core = self.session.core();
        match result {
            Ok(()) => {
                core.sent_specs = update;
                core.rejected_specs = None;
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "helper update failed");
                core.rejected_specs = Some((target.to_vec(), now));
                false
            }
        }
    }

    /// The latest `pong.channelBytes` into the ledger, only while System-wide runs; LUIDs are
    /// mapped through the set the helper was sent (others ignored, SEC-T049 L3).
    pub(crate) fn feed_helper_bytes(&self) {
        let sent: Vec<u64> = {
            let core = self.session.core();
            if !core.system_running() {
                return;
            }
            core.sent_specs.iter().map(|s| s.luid).collect()
        };
        let luids: HashMap<u64, ChannelId> = self
            .channels
            .registry()
            .entries()
            .filter(|e| sent.contains(&e.luid))
            .map(|e| (e.luid, e.channel.id.clone()))
            .collect();
        let bytes = self.platform.system.channel_bytes();
        self.ledger.record_helper(&bytes, &luids);
    }

    /// A structural change always resends; a weight-only change only when the estimator says so.
    fn needs_update(&self, sent: &[ChannelSpec], specs: &[ChannelSpec], now: Instant) -> bool {
        let mut weights = self.session.weights();
        if !same_set(sent, specs) {
            weights.mark_sent(now);
            return true;
        }
        let old = weights_of(sent);
        let resend = weights.needs_resend(&old, now);
        if resend {
            tracing::debug!(?old, new = ?weights_of(specs), "system-wide weights resent");
        }
        resend
    }

    /// The only spec builder (start, weight resend, limit, role, health and cap changes).
    fn channel_specs(&self) -> Result<Vec<ChannelSpec>, AppError> {
        let default = self.platform.net.default_channel();
        let inputs = spec_inputs(&self.channels.registry());
        let health: Vec<(ChannelId, bool)> =
            inputs.iter().map(|c| (c.id.clone(), c.healthy)).collect();
        let weights = self.session.weights().weights(&health);
        build_specs(&inputs, &weights, default.as_deref())
            .ok_or(AppError::new(ErrorCode::NoChannels))
    }
}

/// Sends every exclusion list change to the helper while System-wide runs (serialized with start/stop).
pub(crate) async fn run_exclusion_sync(engine: Arc<Engine>) {
    let mut changes = engine.exclusion_watch();
    while changes.changed().await.is_ok() {
        let _op = engine.session.op.lock().await;
        if engine.session.core().system_running() {
            engine.send_exclusions().await;
        }
    }
}

#[cfg(feature = "testkit")]
impl Engine {
    /// Test hook (fake clock): counts `rates` as rate samples, then runs one watcher step at `now`.
    pub async fn testkit_weights_step(&self, rates: &[(ChannelId, u64)], now: Instant) {
        let _op = self.session.op.lock().await;
        if self.session.feed(rates) {
            self.sync_system_at(now).await;
        }
    }
}
