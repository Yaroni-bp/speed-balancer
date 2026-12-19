//! T030 `SeedStorage` (D15, SEC-AC R27/R29): never writes or deletes, read-only handles that
//! close after each piece read, stamps from the handle, SHA-1 over the served piece, plan-only
//! reads, bounded piece length, fail-closed factory.
#![cfg(feature = "testkit")]

use std::fs::{self, File, OpenOptions};
use std::io::{IoSlice, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use librqbit::storage::TorrentStorage;
use sb_core::api::ErrorCode;
use sb_core::seed::{MAX_PIECE_LEN, SpanFile};
use sb_engine::platform::NetPlatform;
use sb_engine::testkit::{FakeNet, Ledger, TempDir};
use sb_engine::torrent::{
    PieceLayout, PlanFile, SEED_SHARE_MODE, SeedPlan, SeedPlans, SeedStorage, SeedStorageFactory,
    open_for_seed, stamp_of,
};

const PIECE: u64 = 16_384;
const A_LEN: usize = 40_000;
const B_LEN: usize = 30_000;
const HASH: &str = "00112233445566778899aabbccddeeff00112233";
/// Piece 2 covers a[32768..40000] + b[0..9152].
const BOUNDARY_PIECE_IN_A: u64 = 2 * PIECE;

struct Rig {
    dir: TempDir,
    net: Arc<FakeNet>,
    data: Vec<u8>,
}

fn content(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn rig() -> Rig {
    let dir = TempDir::new("seed-storage");
    let a = content(A_LEN, 1);
    let b = content(B_LEN, 7);
    fs::write(dir.path().join("a.bin"), &a).unwrap();
    fs::write(dir.path().join("b.bin"), &b).unwrap();
    let data = [a, b].concat();
    let net = Arc::new(FakeNet::new(Arc::new(Ledger::default())));
    Rig { dir, net, data }
}

impl Rig {
    fn layout(&self) -> PieceLayout {
        let hashes: Vec<u8> = self
            .data
            .chunks(PIECE as usize)
            .flat_map(|p| digest(&SHA1_FOR_LEGACY_USE_ONLY, p).as_ref().to_vec())
            .collect();
        let files = vec![
            SpanFile {
                len: A_LEN as u64,
                padding: false,
            },
            SpanFile {
                len: B_LEN as u64,
                padding: false,
            },
        ];
        PieceLayout::new(PIECE, files, hashes).unwrap()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn plan_file(&self, index: usize, name: &str, selected: bool) -> PlanFile {
        let file = open_for_seed(&self.path(name)).unwrap();
        let stamp = stamp_of(&file, self.net.as_ref() as &dyn NetPlatform).unwrap();
        PlanFile {
            index,
            path: name.to_owned(),
            selected,
            stamp,
        }
    }

    fn plan(&self, files: Vec<PlanFile>) -> Arc<SeedPlan> {
        Arc::new(SeedPlan::new(HASH, self.dir.path().to_owned(), files))
    }

    fn both(&self) -> Arc<SeedPlan> {
        self.plan(vec![
            self.plan_file(0, "a.bin", true),
            self.plan_file(1, "b.bin", true),
        ])
    }

    fn storage(&self, plan: &Arc<SeedPlan>) -> SeedStorage {
        SeedStorage::new(plan.clone(), self.layout(), self.net.clone())
    }
}

fn mtime(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn set_mtime(path: &Path, at: SystemTime) {
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
}

#[test]
fn never_writes_resizes_or_deletes() {
    let rig = rig();
    let plan = rig.both();
    let storage = rig.storage(&plan);
    assert!(storage.pwrite_all(0, 0, b"xx").is_err());
    let slices = [IoSlice::new(b"x"), IoSlice::new(b"y")];
    assert!(storage.pwrite_all_vectored(0, 0, slices).is_err());
    storage.remove_file(0, Path::new("a.bin")).unwrap();
    storage.remove_directory_if_empty(Path::new("")).unwrap();
    assert!(storage.ensure_file_length(0, A_LEN as u64).is_ok());
    assert!(storage.ensure_file_length(0, 1).is_err(), "never truncates");
    assert_eq!(fs::read(rig.path("a.bin")).unwrap(), rig.data[..A_LEN]);
    assert!(rig.dir.path().is_dir());
    assert_eq!(plan.opens(), 0, "none of these opens a file");
}

#[test]
fn opened_files_have_no_write_access_and_share_everything() {
    let rig = rig();
    let mut file: File = open_for_seed(&rig.path("a.bin")).unwrap();
    assert!(file.write_all(b"x").is_err(), "read access only");
    assert_eq!(SEED_SHARE_MODE, 0x1 | 0x2 | 0x4, "READ | WRITE | DELETE");
}

#[test]
fn each_piece_read_opens_and_closes_and_serves_the_exact_bytes() {
    let rig = rig();
    let plan = rig.both();
    let storage = rig.storage(&plan);
    let mut buf = vec![0u8; 100];
    // Partial request inside the boundary piece: the whole piece (a + b) is read and verified.
    storage
        .pread_exact(0, BOUNDARY_PIECE_IN_A + 5, &mut buf)
        .unwrap();
    let at = BOUNDARY_PIECE_IN_A as usize + 5;
    assert_eq!(buf, rig.data[at..at + 100]);
    assert_eq!(plan.opens(), 2, "both files of the piece, once each");
    assert_eq!(plan.handles_open(), 0, "no handle outlives the read");
    let mut tail = vec![0u8; 50];
    storage.pread_exact(1, 0, &mut tail).unwrap();
    assert_eq!(tail, rig.data[A_LEN..A_LEN + 50]);
    assert_eq!(plan.opens(), 2, "same verified piece from the cache");
    storage.pread_exact(1, 20_000, &mut tail).unwrap();
    assert_eq!(plan.opens(), 3);
    assert_eq!(plan.handles_open(), 0);
    assert!(!plan.changed());
}

#[test]
fn a_flipped_byte_with_its_mtime_restored_is_never_served() {
    let rig = rig();
    let plan = rig.both();
    let storage = rig.storage(&plan);
    let path = rig.path("a.bin");
    let before = mtime(&path);
    let mut bytes = fs::read(&path).unwrap();
    bytes[10] ^= 0xFF;
    fs::write(&path, &bytes).unwrap();
    set_mtime(&path, before);
    let mut buf = vec![0u8; 16];
    // Ask for bytes away from the flipped one: the whole piece is verified first.
    assert!(storage.pread_exact(0, 1_000, &mut buf).is_err());
    assert!(plan.changed());
    assert_eq!(buf, vec![0u8; 16], "nothing copied out");
    assert_eq!(plan.handles_open(), 0);
}

#[test]
fn another_file_with_the_same_size_and_mtime_is_a_file_id_mismatch() {
    let rig = rig();
    let plan = rig.both();
    let storage = rig.storage(&plan);
    let path = rig.path("a.bin");
    let before = mtime(&path);
    // Same bytes even, so only the file id tells the copy apart.
    let copy = rig.path("copy.tmp");
    fs::write(&copy, &rig.data[..A_LEN]).unwrap();
    fs::rename(&copy, &path).unwrap();
    set_mtime(&path, before);
    let mut buf = vec![0u8; 16];
    assert!(storage.pread_exact(0, 0, &mut buf).is_err());
    assert!(plan.changed());
}

#[test]
fn a_file_outside_the_plan_errs_without_tripping_changed() {
    let rig = rig();
    let plan = rig.plan(vec![rig.plan_file(0, "a.bin", true)]);
    let storage = rig.storage(&plan);
    let mut buf = vec![0u8; 16];
    assert!(
        storage.pread_exact(1, 0, &mut buf).is_err(),
        "file 1 not planned"
    );
    // The boundary piece needs file 1 too: missing, not changed.
    assert!(
        storage
            .pread_exact(0, BOUNDARY_PIECE_IN_A, &mut buf)
            .is_err()
    );
    assert!(!plan.changed());
    storage.pread_exact(0, 0, &mut buf).unwrap();
    assert_eq!(buf, rig.data[..16]);
}

#[test]
fn pieces_touching_no_selected_file_read_as_zeros_without_any_open() {
    let rig = rig();
    let plan = rig.plan(vec![
        rig.plan_file(0, "a.bin", false),
        rig.plan_file(1, "b.bin", true),
    ]);
    let storage = rig.storage(&plan);
    let mut buf = vec![1u8; 16];
    storage.pread_exact(0, 0, &mut buf).unwrap();
    assert_eq!(buf, vec![0u8; 16]);
    assert_eq!(plan.opens(), 0);
    storage
        .pread_exact(0, BOUNDARY_PIECE_IN_A, &mut buf)
        .unwrap();
    assert_eq!(
        buf,
        rig.data[BOUNDARY_PIECE_IN_A as usize..][..16],
        "boundary piece is needed"
    );
}

#[test]
fn a_rejected_plan_path_opens_nothing() {
    let rig = rig();
    let mut bad = rig.plan_file(0, "a.bin", true);
    bad.path = "../a.bin".to_owned();
    let plan = rig.plan(vec![bad, rig.plan_file(1, "b.bin", true)]);
    let storage = rig.storage(&plan);
    let mut buf = vec![0u8; 16];
    assert!(storage.pread_exact(0, 0, &mut buf).is_err());
    assert_eq!(plan.opens(), 0);
}

#[test]
fn piece_length_over_64_mib_is_an_invalid_torrent() {
    let files = vec![SpanFile {
        len: MAX_PIECE_LEN + 1,
        padding: false,
    }];
    let err = PieceLayout::new(MAX_PIECE_LEN + 1, files.clone(), vec![0; 20]).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidTorrent);
    assert!(PieceLayout::new(MAX_PIECE_LEN, files, vec![0; 40]).is_ok());
}

#[test]
fn the_factory_fails_closed_without_a_plan_and_take_keeps_working() {
    let rig = rig();
    let plans = Arc::new(SeedPlans::default());
    let factory = SeedStorageFactory::new(plans.clone(), rig.net.clone());
    assert!(factory.storage_for(HASH, rig.layout()).is_err());
    plans.insert(HASH, rig.both());
    let storage = factory.storage_for(HASH, rig.layout()).unwrap();
    let taken = storage.take().unwrap();
    let mut buf = vec![0u8; 16];
    taken.pread_exact(1, 100, &mut buf).unwrap();
    assert_eq!(buf, rig.data[A_LEN + 100..A_LEN + 116]);
}
