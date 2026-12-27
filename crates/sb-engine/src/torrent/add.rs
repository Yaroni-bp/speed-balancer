//! Torrent branch of `download_add`: validate the request, plan the output folder, add the
//! selected files to librqbit, then save the new record.

use std::collections::HashSet;
use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, Session};
use sb_core::api::{
    AddSource, AppError, DownloadAddReq, DownloadKind, DownloadState, DownloadSummary, ErrorCode,
};

use super::control::internal;
use super::inspect::InspectedTorrent;
use super::layout::{own_folder, reserve_folder};
use super::session::info_hash_id;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::http::run_blocking;
use crate::ids;
use crate::queue::{NewItem, check_save_dir, new_record, set_state as set_record_state};
use crate::store::{DownloadRecord, TorrentRecord};

/// librqbit errors carry file paths in their text: only an io error kind is kept.
fn add_error(err: &(dyn Error + 'static)) -> AppError {
    let mut current = Some(err);
    while let Some(e) = current {
        if let Some(io_err) = e.downcast_ref::<io::Error>() {
            return EngineError::Io(io::Error::from(io_err.kind())).into();
        }
        current = e.source();
    }
    internal()
}

/// Requested indexes: non-empty, unique, all listed by inspect. Returns their total size.
fn selected_files(torrent: &InspectedTorrent, indexes: &[u32]) -> Result<u64, AppError> {
    let bad = || AppError::invalid_input("fileIndexes");
    let unique: HashSet<u32> = indexes.iter().copied().collect();
    if indexes.is_empty() || unique.len() != indexes.len() {
        return Err(bad());
    }
    let mut size = 0u64;
    for index in indexes {
        let file = torrent
            .files
            .iter()
            .find(|f| f.index == *index)
            .ok_or_else(bad)?;
        size = size.saturating_add(file.size_bytes);
    }
    Ok(size)
}

/// What `torrent_add` decided: the selected files, their size and the output folder
/// (`saveDir`, or a new folder in it when `folder` is set; see `layout`).
struct Plan<'a> {
    file_indexes: &'a [u32],
    size: u64,
    output: PathBuf,
    folder: Option<String>,
    /// Added while the schedule window is closed: `waiting`, added paused.
    held: bool,
}

fn new_torrent_record(
    req: &DownloadAddReq,
    torrent: &InspectedTorrent,
    plan: &Plan<'_>,
) -> Result<DownloadRecord, AppError> {
    let item = NewItem {
        id: ids::uuid_v4()?,
        kind: DownloadKind::Torrent,
        url: format!("magnet:?xt=urn:btih:{}", torrent.info_hash),
        file_name: torrent.name.clone(),
        save_dir: req.save_dir.clone(),
        part_path: plan.output.to_string_lossy().into_owned(),
        size_bytes: Some(plan.size),
        channel_ids: req.channel_ids.clone(),
        state: DownloadState::Downloading,
    };
    let torrent = TorrentRecord {
        info_hash: torrent.info_hash.clone(),
        file_indexes: plan.file_indexes.to_vec(),
        uploaded_bytes: 0,
        seed_wanted: false,
        seed_stamps: Vec::new(),
    };
    let mut record = DownloadRecord {
        torrent: Some(torrent),
        ..new_record(item)
    };
    if plan.held {
        set_record_state(&mut record, DownloadState::Waiting);
    }
    Ok(record)
}

impl Engine {
    /// Adds an inspected torrent (selected files only) and starts it.
    pub async fn torrent_add(
        self: &Arc<Self>,
        req: &DownloadAddReq,
    ) -> Result<DownloadSummary, AppError> {
        let _swap = self.torrent.swap.read().await;
        let (torrent, mut plan) = self.plan_add(req).await?;
        let session = self.torrent_session().await?;
        place(&session, &torrent, &mut plan).await?;
        let record = match self.save_new(req, &torrent, &plan).await {
            Ok(record) => record,
            Err(e) => {
                let _ = session
                    .delete(TorrentIdOrHash::Hash(id20(&torrent)?), false)
                    .await;
                drop_empty_folder(&plan).await;
                return Err(e);
            }
        };
        tracing::info!(download_id = %record.id, info_hash = %torrent.info_hash, "torrent added");
        let id = record.id.clone();
        self.insert_item(record);
        self.emit_torrent(&id);
        self.torrent_summary(&id)
    }

    /// Validates the request and consumes its token; nothing is created yet.
    async fn plan_add<'r>(
        &self,
        req: &'r DownloadAddReq,
    ) -> Result<(InspectedTorrent, Plan<'r>), AppError> {
        let AddSource::Torrent {
            token,
            file_indexes,
        } = &req.source
        else {
            return Err(AppError::invalid_input("source"));
        };
        let save_dir = check_save_dir(&req.save_dir).await?;
        self.check_channel_ids(&req.channel_ids)?;
        let torrent = self
            .torrent
            .take_pending(token)
            .ok_or(AppError::new(ErrorCode::NotFound))?;
        let size = selected_files(&torrent, file_indexes)?;
        self.torrent_items_loaded().await;
        if self.torrent.is_listed(&torrent.info_hash) {
            return Err(AppError::new(ErrorCode::AlreadyExists));
        }
        let paths: Vec<&str> = torrent.files.iter().map(|f| f.path.as_str()).collect();
        let folder = own_folder(torrent.multi_file, &torrent.name, &paths);
        let plan = Plan {
            file_indexes,
            size,
            output: save_dir,
            folder,
            held: self.schedule_holds(false),
        };
        Ok((torrent, plan))
    }

    async fn save_new(
        &self,
        req: &DownloadAddReq,
        torrent: &InspectedTorrent,
        plan: &Plan<'_>,
    ) -> Result<DownloadRecord, AppError> {
        let mut record = new_torrent_record(req, torrent, plan)?;
        let lists = self.settings().categories;
        let category = torrent.category(&lists, |i| plan.file_indexes.contains(&i));
        record.category = Some(category);
        self.store.save_download(&record).await?;
        Ok(record)
    }
}

fn id20(torrent: &InspectedTorrent) -> Result<librqbit::dht::Id20, AppError> {
    info_hash_id(&torrent.info_hash).ok_or_else(internal)
}

/// Adds the planned torrent to librqbit, first creating its own folder when it needs one;
/// that folder goes again (if still empty) when the add fails.
async fn place(
    session: &Arc<Session>,
    torrent: &InspectedTorrent,
    plan: &mut Plan<'_>,
) -> Result<(), AppError> {
    if let Some(name) = plan.folder.clone() {
        let save_dir = plan.output.clone();
        plan.output = run_blocking(move || reserve_folder(&save_dir, &name)).await?;
    }
    let added = add_to_session(session, torrent, plan).await;
    if added.is_err() {
        drop_empty_folder(plan).await;
    }
    added
}

async fn drop_empty_folder(plan: &Plan<'_>) {
    if plan.folder.is_some() {
        let folder = plan.output.clone();
        // Fails while librqbit's files are in it; then they stay with the folder.
        let _ = run_blocking(move || std::fs::remove_dir(folder)).await;
    }
}

async fn add_to_session(
    session: &Arc<Session>,
    torrent: &InspectedTorrent,
    plan: &Plan<'_>,
) -> Result<(), AppError> {
    let only_files = plan
        .file_indexes
        .iter()
        .map(|&i| usize::try_from(i).map_err(|_| AppError::invalid_input("fileIndexes")))
        .collect::<Result<Vec<usize>, AppError>>()?;
    let output_folder = plan
        .output
        .to_str()
        .ok_or_else(|| AppError::invalid_input("saveDir"))?;
    // overwrite stays off: librqbit creates every file new and fails rather than replace one.
    let opts = AddTorrentOptions {
        only_files: Some(only_files),
        output_folder: Some(output_folder.to_owned()),
        paused: plan.held,
        ..AddTorrentOptions::default()
    };
    let bytes = AddTorrent::TorrentFileBytes(torrent.torrent_bytes.clone().into());
    match session.add_torrent(bytes, Some(opts)).await {
        Ok(AddTorrentResponse::Added(..)) => Ok(()),
        Ok(AddTorrentResponse::AlreadyManaged(..)) => Err(AppError::new(ErrorCode::AlreadyExists)),
        Ok(AddTorrentResponse::ListOnly(_)) => Err(internal()),
        Err(e) => Err(add_error(e.as_ref())),
    }
}
