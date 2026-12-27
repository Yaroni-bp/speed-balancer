//! Download commands: add, pause, resume, retry, remove, open (contracts/tauri-ipc.ts).

use std::path::PathBuf;
use std::sync::Arc;

use sb_core::api::{
    AddSource, AppError, DownloadAddReq, DownloadIdReq, DownloadOpenReq, DownloadRemoveReq,
    DownloadState, DownloadSummary, ErrorCode, OpenTarget,
};
use sb_core::input::check_mirrors;

use super::record::new_http_record;
use super::{is_running, set_state, summary};
use crate::engine::Engine;
use crate::http::{self, final_path, is_own_file, reserve_part, run_blocking};
use crate::ids::uuid_v4;
use crate::platform::FileId;
use crate::store::DownloadRecord;
use crate::torrent::DeletePolicy;

/// The syntax part of `check_save_dir`, no disk access. The sb-core rule is Windows syntax, so
/// it is gated to Windows (testkit temp dirs in the Linux container are plain absolute paths).
pub(crate) fn check_save_dir_sync(raw: &str) -> Result<PathBuf, AppError> {
    #[cfg(windows)]
    sb_core::input::check_save_dir(raw)?;
    let dir = PathBuf::from(raw);
    if dir.is_absolute() {
        Ok(dir)
    } else {
        Err(AppError::invalid_input("saveDir"))
    }
}

/// `saveDir` must be an existing absolute folder; write access is proven by creating the part file.
pub(crate) async fn check_save_dir(raw: &str) -> Result<PathBuf, AppError> {
    let dir = check_save_dir_sync(raw)?;
    let probe = dir.clone();
    let is_dir = run_blocking(move || Ok(probe.is_dir())).await?;
    if is_dir {
        Ok(dir)
    } else {
        Err(AppError::invalid_input("saveDir"))
    }
}

/// What `download_open` shows; paths come from the store only.
enum Opening {
    Folder(PathBuf),
    /// The completed file and the identity recorded when the item wrote it.
    OwnFile(PathBuf, Option<FileId>),
}

impl Engine {
    /// Every item of both kinds, oldest first (bootstrap).
    pub async fn downloads(&self) -> Vec<DownloadSummary> {
        self.queue.wait_loaded().await;
        let http: Vec<DownloadSummary> = self.queue.items().values().map(summary).collect();
        let mut list = self.torrent_summaries().await;
        list.extend(http);
        list.sort_by_key(|s| s.added_at);
        list
    }

    /// HTTP: reserves `<name>.sbpart` in `saveDir` (collision-free) and queues it. Torrent: adds
    /// the inspected torrent and starts it.
    pub async fn download_add(
        self: &Arc<Self>,
        req: DownloadAddReq,
    ) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        let (token, links) = match &req.source {
            AddSource::Http { token, mirrors } => (token, mirrors.as_deref().unwrap_or_default()),
            AddSource::Torrent { .. } => return self.torrent_kicked(self.torrent_add(&req).await),
        };
        let probed = self.http.probe(token).ok_or(ErrorCode::NotFound)?;
        self.check_channel_ids(&req.channel_ids)?;
        let mirrors = check_mirrors(&probed.url, links)?;
        let dir = check_save_dir(&req.save_dir).await?;
        let taken = self.reserved_names(&req.save_dir).await;
        let wanted = probed.name.clone();
        let reserved = run_blocking(move || reserve_part(&dir, &wanted, &taken)).await?;
        let id = uuid_v4()?;
        let mut record = new_http_record(id.clone(), &probed, req, reserved);
        record.set_mirrors(&mirrors);
        record.derive_category(&self.settings().categories);
        set_state(&mut record, self.queue_state(false));
        // The ctx moves into the item before its job can start; the offer ends (single-use id).
        if let Some(ctx) = probed.ctx.handoff() {
            self.http.set_ctx(&id, ctx.clone());
        }
        if let Some(handoff) = &probed.handoff {
            self.handoff_end(handoff);
        }
        self.queue.items().insert(id.clone(), record);
        let summary = self.commit_item(&id).await.ok_or(ErrorCode::Internal)?;
        self.queue.kick();
        Ok(summary)
    }

    /// Every id a known channel (both download kinds); empty = the default-route channel.
    pub(crate) fn check_channel_ids(&self, ids: &[String]) -> Result<(), AppError> {
        let reg = self.channels.registry();
        let known = |id: &String| reg.entries().any(|e| &e.channel.id == id);
        if !ids.iter().all(known) {
            return Err(AppError::invalid_input("channelIds"));
        }
        Ok(())
    }

    /// Names of every list item in `dir`, in any state: a completed item's file may have been moved
    /// away, but its name stays its own so a later delete or open can't hit a newcomer. A torrent's
    /// name (its file or folder) counts too.
    pub(crate) async fn reserved_names(&self, dir: &str) -> Vec<String> {
        self.queue.wait_loaded().await;
        let torrents = self.torrent_summaries().await;
        let mut names: Vec<String> = self
            .queue
            .items()
            .values()
            .filter(|r| r.save_dir == dir)
            .map(|r| r.file_name.clone())
            .collect();
        names.extend(
            torrents
                .into_iter()
                .filter(|s| s.save_dir == dir)
                .map(|s| s.name),
        );
        names
    }

    fn require(&self, id: &str) -> Result<DownloadRecord, AppError> {
        self.queue.get(id).ok_or(AppError::new(ErrorCode::NotFound))
    }

    /// Stops a queued, waiting or running item; flushed progress is saved for resume. A user
    /// pause ends "Start now" (FR-045).
    pub async fn download_pause(
        self: &Arc<Self>,
        req: DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        if self.is_torrent(&req.id).await {
            return self.torrent_kicked(self.torrent_pause(&req).await);
        }
        let rec = self.require(&req.id)?;
        let not_started = |s| s == DownloadState::Queued || s == DownloadState::Waiting;
        if !not_started(rec.state) && !is_running(rec.state) {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        // Paused first, so the scheduler can't start it while the job is being stopped.
        let pausable = |s| s == DownloadState::Paused || not_started(s) || is_running(s);
        self.queue.update(&req.id, |r| {
            set_state(r, DownloadState::Paused);
            r.start_now = false;
        });
        let done = http::stop_job(self, &req.id).await;
        self.stats.clear_download(&req.id);
        self.queue.update(&req.id, |r| {
            if pausable(r.state) {
                set_state(r, DownloadState::Paused);
                if let Some(done) = done {
                    r.done_ranges = done;
                }
            }
        });
        self.queue.kick();
        self.commit_item(&req.id)
            .await
            .ok_or(ErrorCode::NotFound.into())
    }

    pub async fn download_resume(
        self: &Arc<Self>,
        req: DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        if self.is_torrent(&req.id).await {
            return self.torrent_kicked(self.torrent_resume(&req).await);
        }
        self.requeue(&req.id, DownloadState::Paused).await
    }

    /// A torrent's slot changed: the scheduler re-counts at once.
    fn torrent_kicked<T>(&self, result: Result<T, AppError>) -> Result<T, AppError> {
        self.queue.kick();
        result
    }

    /// An item in `error` goes back to the queue with its part file and saved ranges; a torrent in
    /// `error` is resumed in its session.
    pub async fn download_retry(
        self: &Arc<Self>,
        req: DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        if let Some(rec) = self.torrent_record(&req.id).await {
            if rec.state != DownloadState::Error {
                return Err(AppError::new(ErrorCode::InvalidState));
            }
            return self.torrent_kicked(self.torrent_resume(&req).await);
        }
        self.requeue(&req.id, DownloadState::Error).await
    }

    async fn requeue(&self, id: &str, from: DownloadState) -> Result<DownloadSummary, AppError> {
        self.queue.wait_loaded().await;
        let rec = self.require(id)?;
        if rec.state != from {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        let state = self.queue_state(rec.start_now);
        self.queue.update(id, |r| {
            set_state(r, state);
            r.error = None;
        });
        let summary = self.commit_item(id).await.ok_or(ErrorCode::NotFound)?;
        self.queue.kick();
        Ok(summary)
    }

    /// Cancel and remove are one action; `deleteFiles` also removes the item's own data.
    pub async fn download_remove(self: &Arc<Self>, req: DownloadRemoveReq) -> Result<(), AppError> {
        self.queue.wait_loaded().await;
        let policy = DeletePolicy::requested(req.delete_files);
        if self.is_torrent(&req.id).await {
            return self.torrent_kicked(self.torrent_remove(&req.id, policy).await);
        }
        self.remove_http(&req.id, policy).await
    }

    /// Opens the completed file (only while it is still the one the item wrote) or the item's
    /// folder; paths come from the store only.
    pub async fn download_open(&self, req: DownloadOpenReq) -> Result<(), AppError> {
        self.queue.wait_loaded().await;
        if let Some(rec) = self.torrent_record(&req.id).await {
            return self.open_torrent(&rec, req.target).await;
        }
        let rec = self.require(&req.id)?;
        let dir = PathBuf::from(&rec.save_dir);
        let opening = match req.target {
            OpenTarget::Folder => Opening::Folder(dir),
            OpenTarget::File if rec.state == DownloadState::Completed => {
                Opening::OwnFile(final_path(&dir, &rec.file_name), rec.file_id)
            }
            OpenTarget::File => return Err(AppError::new(ErrorCode::InvalidState)),
        };
        self.open_path(opening).await
    }

    /// A torrent has no single file identity (`file_id` is `None`): "open file" on a finished
    /// torrent opens its own folder (`part_path`: saveDir or the folder made for it).
    async fn open_torrent(&self, rec: &DownloadRecord, target: OpenTarget) -> Result<(), AppError> {
        let finished = matches!(rec.state, DownloadState::Completed | DownloadState::Seeding);
        if target == OpenTarget::File && !finished {
            return Err(AppError::new(ErrorCode::InvalidState));
        }
        let dir = PathBuf::from(&rec.part_path);
        self.open_path(Opening::Folder(dir)).await
    }

    /// Opens a stored path; a file only while it is still the item's own file.
    async fn open_path(&self, opening: Opening) -> Result<(), AppError> {
        let (shell, net) = (self.platform.shell.clone(), self.platform.net.clone());
        run_blocking(move || {
            let (path, present) = match opening {
                Opening::Folder(path) => {
                    let present = path.exists();
                    (path, present)
                }
                Opening::OwnFile(path, file_id) => {
                    let present = is_own_file(&path, file_id, net.as_ref());
                    (path, present)
                }
            };
            if !present {
                return Ok(Err(AppError::new(ErrorCode::FileMissing)));
            }
            shell.open(&path).map(Ok)
        })
        .await?
    }
}
