//! Mirrors of a ranged run (FR-077): each is checked in the background at run start, so main never
//! waits, and joins the endpoint pool once it proved ranges and main's size. Requests to a mirror
//! carry nothing of main: no browser headers, no validators. Log lines name its index, never the URL.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use sb_core::api::{ChannelId, DownloadId, MirrorSkipReason};
use sb_core::input::{SourceUrl, parse_url};
use sb_core::resume::contradicts;
use tokio::task::JoinSet;

use super::addrs::spread_addrs;
use super::ctx::RequestCtx;
use super::desired_channels;
use super::endpoints::{Source, SourceKind};
use super::probe::{Probed, probe};
use super::shared::JobShared;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::net::client_for;
use crate::store::{DownloadRecord, ValidatorsRecord};

/// One mirror to check, with what the check compares.
struct Candidate {
    engine: Arc<Engine>,
    id: DownloadId,
    index: usize,
    channel: ChannelId,
    url: String,
    /// From the first accepted check; empty before it.
    saved: ValidatorsRecord,
    size: Option<u64>,
    spread: bool,
}

struct Accepted {
    probed: Probed,
    addrs: Vec<SocketAddr>,
}

impl Candidate {
    async fn check(self) -> (usize, Result<Accepted, MirrorSkipReason>) {
        let result = self.accept().await;
        if let Err(reason) = &result {
            tracing::info!(download_id = %self.id, mirror = self.index, ?reason, "mirror skipped");
        }
        (self.index, result)
    }

    async fn accept(&self) -> Result<Accepted, MirrorSkipReason> {
        // Read back from disk, so the link rule applies again.
        let Ok(SourceUrl::Http(url)) = parse_url(&self.url) else {
            return Err(MirrorSkipReason::Unreachable);
        };
        let channel = self.channel.clone();
        let probed = probe(&self.engine, &url, channel, RequestCtx::default())
            .await
            .map_err(|err| match err {
                EngineError::InvalidInput(_) => MirrorSkipReason::SizeMismatch,
                _ => MirrorSkipReason::Unreachable,
            })?;
        self.judge(&probed)?;
        let addrs = if self.spread {
            let client = client_for(self.engine.dialer(), self.channel.clone());
            spread_addrs(&client, &probed.final_url).await
        } else {
            Vec::new()
        };
        Ok(Accepted { probed, addrs })
    }

    fn judge(&self, probed: &Probed) -> Result<(), MirrorSkipReason> {
        if !probed.ranges {
            return Err(MirrorSkipReason::NoRanges);
        }
        if probed.size != self.size {
            return Err(MirrorSkipReason::SizeMismatch);
        }
        let saved = self.saved.to_validators(None);
        if contradicts(&saved, &probed.validators.to_validators(None)) {
            return Err(MirrorSkipReason::Changed);
        }
        Ok(())
    }
}

/// The supervisor's side: running checks and the notes for the record. Dropping it ends the checks.
pub(super) struct Mirrors {
    id: DownloadId,
    checks: JoinSet<(usize, Result<Accepted, MirrorSkipReason>)>,
    rejected: BTreeMap<usize, Option<MirrorSkipReason>>,
}

impl Mirrors {
    /// Checks every mirror the run start left without a note (switch on, ranged run, not `changed`).
    pub(super) fn start(engine: &Arc<Engine>, id: &str, job: &JobShared) -> Self {
        let mut mirrors = Self {
            id: id.to_owned(),
            checks: JoinSet::new(),
            rejected: BTreeMap::new(),
        };
        let Some(rec) = engine.queue.get(id) else {
            return mirrors;
        };
        let channel = desired_channels(engine, &rec.channel_ids)
            .into_iter()
            .next();
        let unnoted = rec.mirrors.into_iter().enumerate();
        for (index, mirror) in unnoted.filter(|(_, m)| m.skip.is_none()) {
            let Some(channel) = channel.clone() else {
                let unreachable = Some(MirrorSkipReason::Unreachable);
                mirrors.rejected.insert(index, unreachable);
                continue;
            };
            let candidate = Candidate {
                engine: engine.clone(),
                id: id.to_owned(),
                index,
                channel,
                url: mirror.url,
                saved: mirror.validators,
                size: job.size,
                spread: job.opts.spread,
            };
            mirrors.checks.spawn(candidate.check());
        }
        mirrors
    }

    /// Each supervisor tick: accepted mirrors join the pool; new notes are saved and sent to the UI.
    pub(super) async fn sync(&mut self, engine: &Engine, job: &JobShared) {
        let mut accepted = false;
        while let Some(joined) = self.checks.try_join_next() {
            match joined {
                Ok((index, Ok(found))) => {
                    self.join_pool(engine, job, (index, found));
                    accepted = true;
                }
                Ok((index, Err(reason))) => {
                    self.rejected.insert(index, Some(reason));
                }
                Err(_) => tracing::error!(download_id = %self.id, "mirror check failed"),
            }
        }
        let mut notes = job.endpoints.mirror_notes();
        notes.extend(&self.rejected);
        let mut changed = false;
        if !notes.is_empty() {
            let update = |r: &mut DownloadRecord| changed = r.note_mirrors(&notes);
            engine.queue.update(&self.id, update);
        }
        if changed {
            engine.commit_item(&self.id).await;
        } else if accepted {
            engine.save_item(&self.id).await;
        }
    }

    /// The first accepted check fixes the mirror's validators; later runs compare with them.
    fn join_pool(&self, engine: &Engine, job: &JobShared, (index, found): (usize, Accepted)) {
        let Accepted { probed, addrs } = found;
        engine.queue.update(&self.id, |r| {
            let mirror = r.mirrors.get_mut(index);
            if let Some(m) = mirror.filter(|m| m.validators == ValidatorsRecord::default()) {
                m.validators = probed.validators.clone();
            }
        });
        let source = Source::new(SourceKind::Mirror(index), &probed);
        job.endpoints.add_mirror(source, &addrs);
        tracing::info!(download_id = %self.id, mirror = index, "mirror in use");
    }
}
