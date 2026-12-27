//! One download run: probe and resume decision → part file → supervised transfer → no-replace
//! rename + Mark-of-the-Web, or an error that keeps the part file and its saved ranges.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sb_core::api::{
    AppError, ChannelId, DownloadId, DownloadNotice, DownloadState, ErrorCode, MirrorSkipReason,
    SingleChannelReason,
};
use sb_core::ranges::RangeSet;
use sb_core::resume::{ResumeDecision, contradicts, decide, restore_done};
use sb_core::segment::Planner;
use url::Url;

use super::addrs::spread_addrs;
use super::ctx::RequestCtx;
use super::endpoints::{Endpoints, Source, SourceKind};
use super::file::{create_part, finish, open_part};
use super::probe::{Probed, probe};
use super::shared::{JobShared, SpeedOpts};
use super::supervise::{TransferEnd, supervise};
use super::{Slot, desired_channels, run_blocking};
use crate::engine::{Engine, now_ms};
use crate::error::EngineError;
use crate::net::{client_for, lock};
use crate::platform::FileId;
use crate::store::DownloadRecord;

/// Re-validations per run (a 200, redirect or wrong Content-Range mid-transfer) before giving up.
const MAX_REVALIDATIONS: usize = 2;
/// No split leaves a piece smaller than this.
const MIN_SEGMENT: u64 = 256 * 1024;
/// How often a starting job looks for an eligible channel while it waits.
const CHANNEL_POLL: Duration = Duration::from_millis(100);

pub(crate) struct Run {
    pub engine: Arc<Engine>,
    pub id: DownloadId,
    pub slot: Slot,
    pub finishing: Arc<AtomicBool>,
}

/// How the part file starts.
enum Plan {
    /// No ranges or unknown size: one plain GET from offset 0.
    Sequential,
    /// From zero; `changed` = saved progress was dropped because the remote file changed.
    Fresh {
        changed: bool,
    },
    Continue(RangeSet),
}

pub(crate) async fn run(run: Run, generation: u64) {
    if let Err(err) = drive(&run).await {
        fail(&run, err).await;
    }
    run.engine.stats.clear_download(&run.id);
    run.engine.http.forget(&run.id, generation);
    run.engine.queue.kick();
}

async fn drive(run: &Run) -> Result<(), EngineError> {
    run.engine.commit_item(&run.id).await;
    let mut status = 0;
    for _ in 0..=MAX_REVALIDATIONS {
        let (job, channels) = start(run).await?;
        *lock(&run.slot) = Some(job.clone());
        match supervise(&run.engine, &run.id, job.clone(), channels).await? {
            TransferEnd::Done => return complete(run, &job).await,
            TransferEnd::Revalidate(answer) => {
                status = answer;
                save_progress(run, &job).await?;
            }
        }
    }
    Err(EngineError::HttpStatus(status))
}

/// Probes the link again, decides resume vs restart and opens the part file.
async fn start(run: &Run) -> Result<(Arc<JobShared>, Vec<ChannelId>), EngineError> {
    let rec = run.engine.queue.get(&run.id).ok_or(ErrorCode::NotFound)?;
    let channel = first_channel(&run.engine, &rec.channel_ids).await?;
    let url = Url::parse(&rec.url).map_err(|_| ErrorCode::InvalidUrl)?;
    let ctx = RequestCtx::start(run.engine.http.ctx(&run.id));
    let probed = probe(&run.engine, &url, channel.clone(), ctx).await?;
    let (file, plan) = open_file(run, &rec, &probed).await?;
    let (planner, changed) = match plan {
        Plan::Sequential => (None, false),
        Plan::Fresh { changed } => (Some(RangeSet::new()), changed),
        Plan::Continue(done) => (Some(done), false),
    };
    let size = probed.size.unwrap_or(0);
    let planner = planner.map(|done| Planner::resume(size, MIN_SEGMENT, done));
    let opts = speed_opts(&run.engine);
    let addrs = if opts.spread && planner.is_some() {
        spread_addrs(&client_for(run.engine.dialer(), channel), &probed.final_url).await
    } else {
        Vec::new()
    };
    let endpoints = Endpoints::new(Source::new(SourceKind::Main, &probed), &addrs);
    let mut job = JobShared::new(file, endpoints, probed.size, planner);
    job.gates = run.engine.rate_gates();
    job.ledger = run.engine.ledger.clone();
    job.download_id = run.id.clone();
    job.opts = opts;
    let job = Arc::new(job);
    record_start(run, &probed, &job, changed).await?;
    Ok((job, rec.channel_ids))
}

fn speed_opts(engine: &Engine) -> SpeedOpts {
    let settings = engine.settings();
    SpeedOpts {
        spread: settings.spread_over_servers,
        auto_tune: settings.auto_tune_connections,
        mirrors: settings.use_mirrors,
    }
}

/// Why this run uses no mirror at all; `None` = each one is checked.
fn mirrors_unused(job: &JobShared) -> Option<MirrorSkipReason> {
    if !job.opts.mirrors {
        return Some(MirrorSkipReason::Off);
    }
    (!job.is_ranged()).then_some(MirrorSkipReason::SingleStream)
}

/// The main file differs from the recorded one, also when nothing was saved yet: the mirrors may
/// still hold the old one.
fn main_differs(rec: &DownloadRecord, now: &Probed) -> bool {
    let resized = matches!((rec.size_bytes, now.size), (Some(old), Some(new)) if old != new);
    let saved = rec.validators.to_validators(None);
    resized || contradicts(&saved, &now.validators.to_validators(None))
}

/// The first channel the item may use; waits up to one health round (interval + timeout), since
/// right after launch every channel is still `checking` and none is eligible yet. Then `no_channels`.
async fn first_channel(engine: &Engine, item: &[ChannelId]) -> Result<ChannelId, EngineError> {
    let timing = engine.timing();
    let deadline = Instant::now() + timing.health + timing.health_timeout;
    loop {
        if let Some(channel) = desired_channels(engine, item).into_iter().next() {
            return Ok(channel);
        }
        if Instant::now() >= deadline {
            return Err(ErrorCode::NoChannels.into());
        }
        tokio::time::sleep(CHANNEL_POLL).await;
    }
}

/// Resume only with a known size, ranges and at least one validator that still matches.
fn plan(rec: &DownloadRecord, now: &Probed) -> Plan {
    let Some(size) = now.size.filter(|_| now.ranges) else {
        return Plan::Sequential;
    };
    if rec.done_ranges.is_empty() {
        return Plan::Fresh { changed: false };
    }
    let saved = rec.validators.to_validators(rec.size_bytes);
    let comparable =
        saved.size.is_some() && (saved.etag.is_some() || saved.last_modified.is_some());
    let same = comparable
        && decide(&saved, &now.validators.to_validators(Some(size))) == ResumeDecision::Continue;
    match restore_done(&rec.done_ranges, size).filter(|_| same) {
        Some(done) => Plan::Continue(done),
        None => Plan::Fresh {
            changed: comparable && !same,
        },
    }
}

async fn open_file(
    run: &Run,
    rec: &DownloadRecord,
    probed: &Probed,
) -> Result<(File, Plan), EngineError> {
    let plan = plan(rec, probed);
    let path = PathBuf::from(&rec.part_path);
    let net = run.engine.platform.net.clone();
    let size = probed.size;
    run_blocking(move || match plan {
        Plan::Continue(done) => match open_part(&path) {
            Ok(file) => Ok((file, Plan::Continue(done))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((
                create_part(&path, size, net.as_ref())?,
                Plan::Fresh { changed: false },
            )),
            Err(e) => Err(e),
        },
        other => Ok((create_part(&path, size, net.as_ref())?, other)),
    })
    .await
}

async fn record_start(
    run: &Run,
    probed: &Probed,
    job: &JobShared,
    changed: bool,
) -> Result<(), EngineError> {
    let reason = match (probed.size, probed.ranges) {
        (None, _) => Some(SingleChannelReason::UnknownSize),
        (Some(_), false) => Some(SingleChannelReason::NoRanges),
        (Some(_), true) => None,
    };
    let done = job.flush().await?;
    run.engine.queue.update(&run.id, |r| {
        if changed || main_differs(r, probed) {
            r.reset_mirrors(Some(MirrorSkipReason::Changed));
        }
        r.reset_mirrors(mirrors_unused(job));
        r.final_url = Some(probed.final_url.to_string());
        r.size_bytes = probed.size;
        r.validators = probed.validators.clone();
        r.single_channel_reason = reason;
        r.done_ranges = done;
        r.state = DownloadState::Downloading;
        r.error = None;
        r.notice = changed.then_some(DownloadNotice::RemoteChangedRestarted);
    });
    run.engine.commit_item(&run.id).await;
    Ok(())
}

async fn save_progress(run: &Run, job: &JobShared) -> Result<(), EngineError> {
    let done = job.flush().await?;
    run.engine.queue.update(&run.id, |r| r.done_ranges = done);
    run.engine.save_item(&run.id).await;
    Ok(())
}

/// Every byte is on disk: rename without replacing, tag the file, mark the item completed.
async fn complete(run: &Run, job: &JobShared) -> Result<(), EngineError> {
    run.finishing.store(true, Ordering::Release);
    job.sync().await?;
    let rec = run.engine.queue.get(&run.id).ok_or(ErrorCode::NotFound)?;
    let size = job.size.unwrap_or_else(|| job.done_bytes());
    let part = PathBuf::from(&rec.part_path);
    // Both the mark and the identity move with the rename, so the final name never exists untagged.
    mark_web(&run.engine, part.clone()).await;
    let file_id = own_id(&run.engine, job).await;
    let dir = PathBuf::from(&rec.save_dir);
    let name = rec.file_name.clone();
    let final_name = run_blocking(move || finish(&part, &dir, &name)).await?;
    run.engine.queue.update(&run.id, |r| {
        r.state = DownloadState::Completed;
        r.completed_at = Some(now_ms());
        r.file_name = final_name;
        r.file_id = file_id;
        r.size_bytes = Some(size);
        r.done_ranges = if size > 0 {
            vec![[0, size]]
        } else {
            Vec::new()
        };
        r.error = None;
    });
    run.engine.http.drop_ctx(&run.id);
    run.engine.commit_item(&run.id).await;
    Ok(())
}

/// Identity of the part file, recorded so delete and open can later prove the file is still ours.
async fn own_id(engine: &Engine, job: &JobShared) -> Option<FileId> {
    let net = engine.platform.net.clone();
    let file = job.file.clone();
    let id = run_blocking(move || net.file_id(&file)).await;
    id.inspect_err(|_| tracing::warn!("file identity unavailable"))
        .ok()
}

/// Mark-of-the-Web (ZoneId=3) so SmartScreen treats the file as downloaded; failure is logged only.
async fn mark_web(engine: &Engine, path: PathBuf) {
    let shell = engine.platform.shell.clone();
    let result = tokio::task::spawn_blocking(move || shell.mark_of_the_web(&path)).await;
    if !matches!(result, Ok(Ok(()))) {
        tracing::warn!("mark-of-the-web failed");
    }
}

/// 401/403 on a browser-handed item whose cookies are gone (a restart): the user must hand it over
/// again (FR-051); every other failure keeps its own code.
fn auth_error(run: &Run, err: EngineError) -> AppError {
    let denied = matches!(err, EngineError::HttpStatus(401 | 403));
    let from_browser = run
        .engine
        .queue
        .get(&run.id)
        .is_some_and(|r| r.from_browser);
    if denied && from_browser && run.engine.http.ctx(&run.id).is_none() {
        return AppError::new(ErrorCode::BrowserAuthRequired);
    }
    AppError::from(err)
}

/// The item keeps its part file and flushed ranges, so Retry continues where it stopped.
async fn fail(run: &Run, err: EngineError) {
    let job = lock(&run.slot).clone();
    let done = match job {
        Some(job) => job.flush().await.ok(),
        None => None,
    };
    let error = auth_error(run, err);
    tracing::warn!(download_id = %run.id, code = ?error.code, "download failed");
    run.engine.queue.update(&run.id, |r| {
        r.state = DownloadState::Error;
        r.error = Some(error);
        if let Some(done) = done {
            r.done_ranges = done;
        }
    });
    run.engine.commit_item(&run.id).await;
}
