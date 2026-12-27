//! `torrent_inspect` / `torrent_inspect_cancel`: read a `.torrent` or fetch a magnet's metadata
//! (cancellable), check it, and hand out a `SourceToken` for `download_add`.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse};
use sb_core::api::{
    AppError, ErrorCode, TorrentInspectCancelReq, TorrentInspectReq, TorrentMeta, TorrentSource,
};
use sb_core::input::{check_torrent_path, parse_magnet};
use tokio::sync::Notify;

use super::inspect::{InspectedTorrent, inspect_bytes};
use super::trackers::filtered_magnet;
use crate::engine::Engine;
use crate::ids;
use crate::net::lock;

const INSPECT_ID_FIELD: &str = "inspectId";
/// Same cap as `sb_core::input` (not exported there); re-checked here because the file may grow
/// between the size check and the read.
const MAX_TORRENT_FILE_BYTES: u64 = 10 * 1024 * 1024;

fn invalid() -> AppError {
    AppError::new(ErrorCode::InvalidTorrent)
}

impl Engine {
    /// Checks a `.torrent` file or fetches a magnet's metadata; every path is validated first.
    pub async fn torrent_inspect(
        self: &Arc<Self>,
        req: TorrentInspectReq,
    ) -> Result<TorrentMeta, AppError> {
        if !ids::is_uuid(&req.inspect_id) {
            return Err(AppError::invalid_input(INSPECT_ID_FIELD));
        }
        self.torrent_items_loaded().await;
        let torrent = match req.source {
            TorrentSource::File { path } => read_torrent_file(PathBuf::from(path)).await?,
            TorrentSource::Magnet { uri } => self.fetch_magnet(&req.inspect_id, &uri).await?,
        };
        self.register_inspected(torrent).await
    }

    /// Stops a running magnet fetch; that `torrent_inspect` returns `metadata_cancelled`.
    pub fn torrent_inspect_cancel(&self, req: TorrentInspectCancelReq) -> Result<(), AppError> {
        if !ids::is_uuid(&req.inspect_id) {
            return Err(AppError::invalid_input(INSPECT_ID_FIELD));
        }
        if let Some(cancel) = lock(&self.torrent.inspects).get(&req.inspect_id) {
            cancel.notify_one();
        }
        Ok(())
    }

    /// Test door: inspects raw `.torrent` bytes (file paths are Windows-only syntax).
    #[cfg(any(test, feature = "testkit"))]
    pub async fn torrent_inspect_bytes(&self, bytes: &[u8]) -> Result<TorrentMeta, AppError> {
        self.torrent_items_loaded().await;
        self.register_inspected(inspect_bytes(bytes)?).await
    }

    /// `already_exists` for a listed info-hash; otherwise a fresh token for `download_add`.
    /// The category comes from the largest file; its folder is made ready here (§16.6).
    async fn register_inspected(&self, torrent: InspectedTorrent) -> Result<TorrentMeta, AppError> {
        if self.torrent.is_listed(&torrent.info_hash) {
            return Err(AppError::new(ErrorCode::AlreadyExists));
        }
        let category = torrent.category(&self.settings().categories, |_| true);
        let suggestion = self.category_suggestion(category).await;
        let token = ids::uuid_v4()?;
        let meta = TorrentMeta {
            token: token.clone(),
            name: torrent.name.clone(),
            info_hash: torrent.info_hash.clone(),
            size_bytes: torrent.size_bytes,
            files: torrent.files.clone(),
            category,
            suggested_dir: suggestion.dir,
            dir_fallback: suggestion.fallback,
        };
        self.torrent.remember(token, torrent);
        Ok(meta)
    }

    /// librqbit `list_only` resolves the metadata; the magnet it sees has filtered trackers.
    async fn fetch_magnet(
        self: &Arc<Self>,
        inspect_id: &str,
        uri: &str,
    ) -> Result<InspectedTorrent, AppError> {
        let link = parse_magnet(uri)?;
        if self.torrent.is_listed(&link.info_hash) {
            return Err(AppError::new(ErrorCode::AlreadyExists));
        }
        let magnet = filtered_magnet(&link.uri)?;
        // Registered before the session starts, so a cancel during a first start is not lost.
        let cancel = InspectGuard::register(self, inspect_id);
        tracing::info!(info_hash = %link.info_hash, "fetching torrent metadata");
        let listed = tokio::select! {
            res = self.list_magnet(&magnet) => res?,
            () = cancel.notify.notified() => return Err(AppError::new(ErrorCode::MetadataCancelled)),
        };
        match listed {
            AddTorrentResponse::ListOnly(listed) => inspect_bytes(&listed.torrent_bytes),
            _ => Err(AppError::new(ErrorCode::AlreadyExists)),
        }
    }

    /// Starts again on the new session when the old one is replaced meanwhile. Holds no `swap` lock,
    /// so a slow fetch never delays that.
    async fn list_magnet(self: &Arc<Self>, magnet: &str) -> Result<AddTorrentResponse, AppError> {
        let mut replaced = self.torrent.session_gen.subscribe();
        loop {
            replaced.mark_unchanged();
            let session = self.torrent_session().await?;
            let opts = AddTorrentOptions {
                list_only: true,
                ..AddTorrentOptions::default()
            };
            let listed = tokio::select! {
                biased;
                _ = replaced.changed() => continue,
                listed = session.add_torrent(AddTorrent::from_url(magnet), Some(opts)) => listed,
            };
            match listed {
                Ok(listed) => return Ok(listed),
                // The replaced session's own errors mean nothing.
                Err(_) if replaced.has_changed().unwrap_or(false) => {}
                Err(_) => return Err(invalid()),
            }
        }
    }
}

/// The cancel handle of one running inspect; removed on every exit path.
struct InspectGuard<'a> {
    engine: &'a Engine,
    id: String,
    notify: Arc<Notify>,
}

impl<'a> InspectGuard<'a> {
    fn register(engine: &'a Engine, id: &str) -> Self {
        let notify = Arc::new(Notify::new());
        lock(&engine.torrent.inspects).insert(id.to_owned(), notify.clone());
        Self {
            engine,
            id: id.to_owned(),
            notify,
        }
    }
}

impl Drop for InspectGuard<'_> {
    fn drop(&mut self) {
        lock(&self.engine.torrent.inspects).remove(&self.id);
    }
}

/// Path syntax, extension and size first (sb-core), then at most 10 MiB read off the runtime.
async fn read_torrent_file(path: PathBuf) -> Result<InspectedTorrent, AppError> {
    check_torrent_path(&path)?;
    let read = move || -> Result<Vec<u8>, AppError> {
        let file = std::fs::File::open(&path).map_err(|_| invalid())?;
        let mut bytes = Vec::new();
        file.take(MAX_TORRENT_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_TORRENT_FILE_BYTES {
            return Err(invalid());
        }
        Ok(bytes)
    };
    let bytes = tokio::task::spawn_blocking(read)
        .await
        .map_err(|_| AppError::new(ErrorCode::Internal))??;
    inspect_bytes(&bytes)
}
