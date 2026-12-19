//! Seeding start (ARCHITECTURE §15.4 Start): re-inspected copy, a stat pre-check from open
//! handles, the plan, `checking`, then `add_torrent` paused so librqbit only runs its check.
//! Nothing is ever downloaded: the check result decides in the seed tick (`gate`).

use std::path::PathBuf;
use std::sync::Arc;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, torrent_from_bytes};
use sb_core::api::{AppError, DownloadIdReq, DownloadState, DownloadSummary, ErrorCode};
use sb_core::names::check_relative_path;
use sb_core::seed::touched_files;

use super::super::Item;
use super::super::inspect::InspectedTorrent;
use super::super::session::handle_for;
use super::super::status::summary;
use super::plans::{PlanFile, SeedPlan, open_for_seed, stamp_of};
use super::storage::PieceLayout;
use crate::engine::{Engine, now_ms};
use crate::http::run_blocking;
use crate::platform::NetPlatform;
use crate::store::DownloadRecord;

fn code(code: ErrorCode) -> AppError {
    AppError::new(code)
}

/// Piece geometry from the checked `.torrent` bytes; piece length over 64 MiB → `invalid_torrent`.
fn layout_of(torrent: &InspectedTorrent) -> Result<PieceLayout, AppError> {
    let reject = || code(ErrorCode::InvalidTorrent);
    let meta = torrent_from_bytes(&torrent.torrent_bytes).map_err(|_| reject())?;
    let info = meta.info.data.validate().map_err(|_| reject())?;
    PieceLayout::from_info(&info)
}

/// What the pre-check reads: the selected files and their boundary neighbours.
struct PlanInput {
    info_hash: String,
    output: PathBuf,
    /// (index, path, size, selected) of each touched listed file.
    files: Vec<(usize, String, u64, bool)>,
}

impl PlanInput {
    fn new(record: &DownloadRecord, torrent: &InspectedTorrent, layout: &PieceLayout) -> Self {
        let selected: Vec<usize> = record
            .torrent
            .iter()
            .flat_map(|t| t.file_indexes.iter())
            .filter_map(|&i| usize::try_from(i).ok())
            .collect();
        let touched = touched_files(&selected, layout.piece_len(), layout.files());
        let files = torrent
            .files
            .iter()
            .filter_map(|f| Some((usize::try_from(f.index).ok()?, f)))
            .filter(|(index, _)| touched.contains(index))
            .map(|(index, f)| {
                (
                    index,
                    f.path.clone(),
                    f.size_bytes,
                    selected.contains(&index),
                )
            })
            .collect();
        Self {
            info_hash: torrent.info_hash.clone(),
            output: PathBuf::from(&record.part_path),
            files,
        }
    }
}

/// Stamps every touched file from an open handle. A selected file missing, not regular or of
/// another size → `files_changed`; a missing neighbour is left out (its boundary pieces fail).
fn build_plan(input: PlanInput, net: &dyn NetPlatform) -> Result<SeedPlan, AppError> {
    let mut files = Vec::new();
    for (index, path, size, selected) in input.files {
        let full = check_relative_path(&path)
            .map(|rel| input.output.join(rel))
            .map_err(|_| code(ErrorCode::InvalidTorrent))?;
        let stamp = open_for_seed(&full).and_then(|file| stamp_of(&file, net));
        match stamp {
            Ok(stamp) if !selected || stamp.size == size => files.push(PlanFile {
                index,
                path,
                selected,
                stamp,
            }),
            _ if selected => return Err(code(ErrorCode::FilesChanged)),
            _ => {}
        }
    }
    Ok(SeedPlan::new(&input.info_hash, input.output, files))
}

impl Engine {
    /// "Start seeding" for a completed torrent: returns at once with `checking`.
    pub async fn torrent_seed_start(
        self: &Arc<Self>,
        req: &DownloadIdReq,
    ) -> Result<DownloadSummary, AppError> {
        let record = self
            .torrent_record(&req.id)
            .await
            .ok_or(code(ErrorCode::NotFound))?;
        if record.state != DownloadState::Completed {
            return Err(code(ErrorCode::InvalidState));
        }
        // The seeding session shares the download session's SOCKS server.
        self.torrent_session().await?;
        self.seed_begin(record).await?;
        self.torrent
            .items()
            .get(&req.id)
            .map(summary)
            .ok_or(code(ErrorCode::NotFound))
    }

    /// Completion with `keepSeeding` and launch: a refused start leaves the item `completed` with
    /// `files_changed` (or the start error) and clears `seedWanted`.
    pub(in crate::torrent) async fn seed_auto(self: &Arc<Self>, id: &str) {
        let Some(record) = self.torrent_record(id).await else {
            return;
        };
        if let Err(e) = self.seed_begin(record).await {
            tracing::info!(download_id = %id, code = ?e.code, "seeding not started");
            self.seed_update(id, |item| {
                item.record.state = DownloadState::Completed;
                item.record.error = Some(e);
                if let Some(t) = item.record.torrent.as_mut() {
                    t.seed_wanted = false;
                }
            })
            .await;
        }
    }

    /// Steps 1–4: copy, pre-check, plan, `checking`, paused add. Nothing added on any error.
    async fn seed_begin(self: &Arc<Self>, record: DownloadRecord) -> Result<(), AppError> {
        let torrent = self
            .released_torrent(&record)
            .await
            .ok_or(code(ErrorCode::InvalidTorrent))?;
        let layout = layout_of(&torrent)?;
        let input = PlanInput::new(&record, &torrent, &layout);
        let net = self.platform.net.clone();
        let plan = run_blocking(move || Ok(build_plan(input, net.as_ref()))).await??;
        let hash = torrent.info_hash.clone();
        self.torrent.seed.plans.insert(&hash, Arc::new(plan));
        if let Err(e) = self.seed_add(&record, &torrent).await {
            self.torrent.seed.plans.remove(&hash);
            return Err(e);
        }
        self.seed_update(&record.id, |item| {
            item.record.state = DownloadState::Checking;
            // Bulk remove keeps files of any item with `completed_at`; legacy records may lack it.
            item.record.completed_at.get_or_insert_with(now_ms);
            item.record.error = None;
            item.record.notice = None;
            item.live.checked_bytes = 0;
            item.live.seed_pause = None;
            item.live.uploaded_seen = 0;
        })
        .await;
        tracing::info!(download_id = %record.id, info_hash = %hash, "seeding check started");
        Ok(())
    }

    /// Paused add: librqbit checks every piece through `SeedStorage`, then waits for the guard.
    async fn seed_add(
        self: &Arc<Self>,
        record: &DownloadRecord,
        torrent: &InspectedTorrent,
    ) -> Result<(), AppError> {
        let session = self.seed_session().await?;
        if let Some(old) = handle_for(&session, &torrent.info_hash) {
            let _ = session
                .delete(TorrentIdOrHash::Hash(old.info_hash()), false)
                .await;
        }
        let only_files = record
            .torrent
            .iter()
            .flat_map(|t| t.file_indexes.iter())
            .filter_map(|&i| usize::try_from(i).ok())
            .collect();
        let opts = AddTorrentOptions {
            paused: true,
            overwrite: true,
            only_files: Some(only_files),
            output_folder: Some(record.part_path.clone()),
            ..AddTorrentOptions::default()
        };
        // `torrent_bytes` is inspect's rebuild: only allowed HTTP(S) trackers (D10, no UDP).
        let bytes = AddTorrent::TorrentFileBytes(torrent.torrent_bytes.clone().into());
        match session.add_torrent(bytes, Some(opts)).await {
            Ok(AddTorrentResponse::Added(..)) => Ok(()),
            _ => Err(code(ErrorCode::Internal)),
        }
    }

    /// Changes one item under the lock, then saves and emits it.
    pub(in crate::torrent) async fn seed_update(&self, id: &str, change: impl FnOnce(&mut Item)) {
        let record = {
            let mut items = self.torrent.items();
            let Some(item) = items.get_mut(id) else {
                return;
            };
            change(item);
            item.record.clone()
        };
        if let Err(e) = self.store.save_download(&record).await {
            tracing::warn!(download_id = %id, error = %e, "saving torrent state failed");
        }
        self.emit_torrent(id);
    }
}
