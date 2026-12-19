//! `SeedStorage` (D15): librqbit 9.1 `TorrentStorage` that never writes, truncates or deletes,
//! holds no handle between reads and returns file bytes only from a whole piece whose SHA-1
//! over the exact buffer matched `info.pieces`. librqbit's trait forces `anyhow` here.

use std::collections::{HashMap, VecDeque};
use std::io::IoSlice;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail};
use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata, ValidatedTorrentMetaV1Info};
use sb_core::api::{AppError, ErrorCode};
use sb_core::seed::{SpanFile, cache_cap, locate, piece_len_ok, span, stamps_match};

use super::plans::{PlanFile, SeedPlan, SeedPlans, stamp_of};
use crate::net::lock;
use crate::platform::NetPlatform;

const SHA1_LEN: usize = 20;

/// Piece geometry and hashes of one torrent, librqbit file order (padding included).
#[derive(Debug, Clone)]
pub struct PieceLayout {
    piece_len: u64,
    files: Vec<SpanFile>,
    hashes: Vec<u8>,
}

impl PieceLayout {
    /// Piece length over 64 MiB or a hash list that does not fit → `invalid_torrent`.
    pub fn new(piece_len: u64, files: Vec<SpanFile>, hashes: Vec<u8>) -> Result<Self, AppError> {
        let total: u64 = files.iter().map(|f| f.len).sum();
        let pieces = usize::try_from(total.div_ceil(piece_len.max(1))).ok();
        let fits = pieces.and_then(|p| p.checked_mul(SHA1_LEN)) == Some(hashes.len());
        if !piece_len_ok(piece_len) || !fits {
            return Err(AppError::new(ErrorCode::InvalidTorrent));
        }
        Ok(Self {
            piece_len,
            files,
            hashes,
        })
    }

    pub fn from_info<B: AsRef<[u8]>>(
        info: &ValidatedTorrentMetaV1Info<B>,
    ) -> Result<Self, AppError> {
        let piece_len = u64::from(info.lengths().default_piece_length());
        let files = info
            .iter_file_details()
            .map(|d| SpanFile {
                len: d.len,
                padding: d.attrs().padding,
            })
            .collect();
        let hashes = info.info().pieces.as_ref().to_vec();
        Self::new(piece_len, files, hashes)
    }

    pub fn piece_len(&self) -> u64 {
        self.piece_len
    }

    pub fn files(&self) -> &[SpanFile] {
        &self.files
    }

    fn hash(&self, piece: u32) -> Option<&[u8]> {
        let start = usize::try_from(piece).ok()?.checked_mul(SHA1_LEN)?;
        self.hashes.get(start..start.checked_add(SHA1_LEN)?)
    }
}

/// Verified pieces only, oldest out first once over `cap` bytes.
#[derive(Debug)]
struct PieceCache {
    cap: u64,
    used: u64,
    order: VecDeque<u32>,
    pieces: HashMap<u32, Arc<[u8]>>,
}

impl PieceCache {
    fn new(cap: u64) -> Self {
        Self {
            cap,
            used: 0,
            order: VecDeque::new(),
            pieces: HashMap::new(),
        }
    }

    fn get(&self, piece: u32) -> Option<Arc<[u8]>> {
        self.pieces.get(&piece).cloned()
    }

    fn put(&mut self, piece: u32, data: Arc<[u8]>) {
        if self.pieces.contains_key(&piece) {
            return;
        }
        self.used += data.len() as u64;
        self.pieces.insert(piece, data);
        self.order.push_back(piece);
        while self.used > self.cap
            && let Some(old) = self.order.pop_front()
        {
            if let Some(gone) = self.pieces.remove(&old) {
                self.used -= gone.len() as u64;
            }
        }
    }
}

/// Read-only storage over one plan.
pub struct SeedStorage {
    plan: Arc<SeedPlan>,
    layout: Arc<PieceLayout>,
    net: Arc<dyn NetPlatform>,
    cache: Arc<Mutex<PieceCache>>,
}

impl SeedStorage {
    pub fn new(plan: Arc<SeedPlan>, layout: PieceLayout, net: Arc<dyn NetPlatform>) -> Self {
        let cache = PieceCache::new(cache_cap(layout.piece_len));
        Self {
            plan,
            layout: Arc::new(layout),
            net,
            cache: Arc::new(Mutex::new(cache)),
        }
    }

    /// A whole piece, read and SHA-1-checked (or from the verified cache).
    fn verified_piece(&self, piece: u32) -> anyhow::Result<Arc<[u8]>> {
        if let Some(hit) = lock(&self.cache).get(piece) {
            return Ok(hit);
        }
        let data: Arc<[u8]> = self.read_piece(piece)?.into();
        let expected = self
            .layout
            .hash(piece)
            .ok_or_else(|| anyhow!("no piece hash"))?;
        if digest(&SHA1_FOR_LEGACY_USE_ONLY, &data).as_ref() != expected {
            self.plan.mark_changed(None);
            bail!("piece hash mismatch");
        }
        lock(&self.cache).put(piece, data.clone());
        Ok(data)
    }

    /// Reads every span of the piece; a span in a file outside the plan → Err (missing piece).
    fn read_piece(&self, piece: u32) -> anyhow::Result<Vec<u8>> {
        let spans = span(piece, self.layout.piece_len, &self.layout.files);
        let total: u64 = spans.iter().map(|s| s.len).sum();
        // Bounded: the layout refused piece lengths over 64 MiB.
        let mut buf = vec![0u8; usize::try_from(total)?];
        let mut at = 0usize;
        for s in spans {
            let len = usize::try_from(s.len)?;
            if !s.padding {
                let file = self
                    .plan
                    .file(s.file)
                    .ok_or_else(|| anyhow!("file outside the plan"))?;
                self.read_span(file, s.offset, &mut buf[at..at + len])?;
            }
            at += len;
        }
        Ok(buf)
    }

    /// Open → stamp from the handle → read → close. A stamp mismatch or a vanished file trips
    /// `changed`; data the stamped size never had is only missing.
    fn read_span(&self, file: &PlanFile, offset: u64, out: &mut [u8]) -> anyhow::Result<()> {
        let open = match self.plan.open(file) {
            Ok(open) => open,
            Err(e) => {
                if e.kind() == std::io::ErrorKind::NotFound {
                    self.plan.mark_changed(Some(file.index));
                }
                bail!("seed file not opened");
            }
        };
        let now = stamp_of(&open.file, self.net.as_ref())?;
        if !stamps_match(&file.stamp, &now) {
            self.plan.mark_changed(Some(file.index));
            bail!("seed file stamp mismatch");
        }
        if offset.saturating_add(out.len() as u64) > now.size {
            bail!("range not on disk");
        }
        read_at(&open.file, offset, out)?;
        Ok(())
    }

    /// Whether any span of the piece lies in a selected file (else librqbit never needs it).
    fn needed(&self, piece: u32) -> bool {
        span(piece, self.layout.piece_len, &self.layout.files)
            .iter()
            .any(|s| self.plan.file(s.file).is_some_and(|f| f.selected))
    }
}

#[cfg(unix)]
fn read_at(file: &std::fs::File, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(out, offset)
}

#[cfg(windows)]
fn read_at(file: &std::fs::File, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0usize;
    while done < out.len() {
        match file.seek_read(&mut out[done..], offset + done as u64)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => done += n,
        }
    }
    Ok(())
}

impl TorrentStorage for SeedStorage {
    /// Opens and checks nothing: the first reads do.
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }

    /// Files outside the plan → Err. Pieces touching no selected file read as zeros without any
    /// open, so librqbit's check marks them missing without flagging the neighbour file broken.
    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        if self.plan.file(file_id).is_none() {
            bail!("file outside the plan");
        }
        let piece_len = self.layout.piece_len;
        let abs =
            locate(file_id, offset, &self.layout.files).ok_or_else(|| anyhow!("bad offset"))?;
        let piece = u32::try_from(abs / piece_len)?;
        if !self.needed(piece) {
            buf.fill(0);
            return Ok(());
        }
        let data = self.verified_piece(piece)?;
        let from = usize::try_from(abs - u64::from(piece) * piece_len)?;
        let to = from.checked_add(buf.len()).filter(|&to| to <= data.len());
        let to = to.ok_or_else(|| anyhow!("read crosses a piece"))?;
        buf.copy_from_slice(&data[from..to]);
        Ok(())
    }

    fn pwrite_all(&self, _: usize, _: u64, _: &[u8]) -> anyhow::Result<()> {
        bail!("seeding storage never writes")
    }

    fn pwrite_all_vectored(&self, _: usize, _: u64, _: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
        bail!("seeding storage never writes")
    }

    /// User files are deleted only by the engine's own `deleteFiles` path.
    fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    /// Never resizes: Ok only when the length already equals the stamp.
    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        match self.plan.file(file_id) {
            Some(f) if f.stamp.size == length => Ok(()),
            _ => bail!("seed file length differs"),
        }
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self {
            plan: self.plan.clone(),
            layout: self.layout.clone(),
            net: self.net.clone(),
            cache: self.cache.clone(),
        }))
    }
}

/// The seeding session's `default_storage_factory`: no plan for the hash → Err (fail closed).
#[derive(Clone)]
pub struct SeedStorageFactory {
    plans: Arc<SeedPlans>,
    net: Arc<dyn NetPlatform>,
}

impl SeedStorageFactory {
    pub fn new(plans: Arc<SeedPlans>, net: Arc<dyn NetPlatform>) -> Self {
        Self { plans, net }
    }

    pub fn storage_for(&self, info_hash: &str, layout: PieceLayout) -> anyhow::Result<SeedStorage> {
        let plan = self
            .plans
            .get(info_hash)
            .ok_or_else(|| anyhow!("no seed plan"))?;
        Ok(SeedStorage::new(plan, layout, self.net.clone()))
    }
}

impl StorageFactory for SeedStorageFactory {
    type Storage = SeedStorage;

    fn create(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<SeedStorage> {
        let layout =
            PieceLayout::from_info(&metadata.info).map_err(|_| anyhow!("piece layout refused"))?;
        self.storage_for(&shared.info_hash.as_string(), layout)
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}
