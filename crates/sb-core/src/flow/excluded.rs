//! L06 excluded apps (ARCHITECTURE §16.4): their new flows go to the `isDefault` channel while it is
//! eligible, else to the fastest eligible channel, kept per app until that channel fails.

use super::{Assigner, ChannelIdx};
use crate::exclusions::ExclusionKey;
use crate::ipc::ChannelSpec;

/// Upper bound of apps remembered on a fallback channel (= the exclusion list limit).
pub const MAX_EXCLUDED_STICKY: usize = crate::ipc::MAX_EXCLUSIONS;

impl Assigner {
    /// Replaces the excluded set (already checked with `ipc::validate_exclusion_keys`); applies to new
    /// flows only. Fallback entries of apps no longer in the set are dropped.
    pub fn set_exclusions(&mut self, keys: Vec<ExclusionKey>) {
        self.exclusions = keys.into_iter().collect();
        let set = &self.exclusions;
        self.excluded_sticky.retain(|key, _| set.contains(key));
    }

    pub fn exclusion_count(&self) -> usize {
        self.exclusions.len()
    }

    pub fn excludes(&self, app: &ExclusionKey) -> bool {
        self.exclusions.contains(app)
    }

    /// Channel for a new flow of excluded `app`; only ever a `healthy` one (so never capped or
    /// `closeFlows`). `None` when nothing is healthy: the caller then uses the normal (paused) rule.
    pub fn assign_excluded(&mut self, app: &ExclusionKey) -> Option<ChannelIdx> {
        let kept = self.excluded_sticky.get(app).copied();
        if let Some(spec) = kept.and_then(|luid| self.healthy_luid(luid)) {
            return Some(spec.if_index);
        }
        self.excluded_sticky.remove(app);
        if let Some(spec) = self.default_spec().filter(|s| s.healthy) {
            return Some(spec.if_index);
        }
        let best = *self.fastest_healthy()?;
        if self.excluded_sticky.len() < MAX_EXCLUDED_STICKY {
            self.excluded_sticky.insert(app.clone(), best.luid);
        }
        Some(best.if_index)
    }

    /// After a channel set change: fallback entries whose channel left the set or turned unhealthy go.
    pub(super) fn prune_excluded(&mut self) {
        let healthy: Vec<u64> = self.healthy().map(|s| s.luid).collect();
        self.excluded_sticky
            .retain(|_, luid| healthy.contains(luid));
    }

    fn healthy_luid(&self, luid: u64) -> Option<&ChannelSpec> {
        self.healthy().find(|s| s.luid == luid)
    }
}
