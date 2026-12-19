//! Seeding without file locks (L12, ARCHITECTURE §15.4): piece/file spans, file stamps and the
//! piece-length bounds. Pure; the engine's `SeedStorage` does the reads.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Largest piece length a seeding torrent may have; larger → `invalid_torrent` (bounded buffers).
pub const MAX_PIECE_LEN: u64 = 64 * 1024 * 1024;
/// Verified-piece cache size floor; the cache always holds at least two pieces.
pub const CACHE_FLOOR: u64 = 32 * 1024 * 1024;

/// What a file looked like when seeding checked it: size, last-write time and file identity
/// (volume serial + file index), all read from one open handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stamp {
    pub size: u64,
    /// Last-write time, nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
    pub volume: u64,
    pub index: u64,
}

/// `true` only when every part is equal: a copy with the same size and time has another file id.
pub fn stamps_match(saved: &Stamp, now: &Stamp) -> bool {
    saved == now
}

/// One torrent file in librqbit order, padding files included (their bytes are zeros).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanFile {
    pub len: u64,
    pub padding: bool,
}

/// The part of one file a piece covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSpan {
    /// librqbit file index.
    pub file: usize,
    /// Offset inside the file.
    pub offset: u64,
    pub len: u64,
    pub padding: bool,
}

/// `0 < piece_len <= MAX_PIECE_LEN`.
pub fn piece_len_ok(piece_len: u64) -> bool {
    piece_len > 0 && piece_len <= MAX_PIECE_LEN
}

/// Verified-piece cache size: `max(CACHE_FLOOR, 2 pieces)`.
pub fn cache_cap(piece_len: u64) -> u64 {
    CACHE_FLOOR.max(piece_len.saturating_mul(2))
}

fn total_len(files: &[SpanFile]) -> u64 {
    files.iter().fold(0u64, |sum, f| sum.saturating_add(f.len))
}

/// The files a piece covers, in order (zero-length files skipped); empty for a piece past the end.
pub fn span(piece: u32, piece_len: u64, files: &[SpanFile]) -> Vec<FileSpan> {
    let start = u64::from(piece).saturating_mul(piece_len);
    let end = start.saturating_add(piece_len).min(total_len(files));
    let mut spans = Vec::new();
    let mut pos = 0u64;
    for (file, f) in files.iter().enumerate() {
        let file_end = pos.saturating_add(f.len);
        let from = start.max(pos);
        let to = end.min(file_end);
        if from < to {
            spans.push(FileSpan {
                file,
                offset: from - pos,
                len: to - from,
                padding: f.padding,
            });
        }
        pos = file_end;
    }
    spans
}

/// Torrent-wide offset of `offset` inside `file`; `None` past the file's end or for a bad index.
pub fn locate(file: usize, offset: u64, files: &[SpanFile]) -> Option<u64> {
    let f = files.get(file)?;
    if offset > f.len {
        return None;
    }
    let before = total_len(&files[..file]);
    before.checked_add(offset)
}

/// The selected files plus every non-padding file sharing a piece with one of them (the
/// neighbours whose bytes the boundary pieces need).
pub fn touched_files(selected: &[usize], piece_len: u64, files: &[SpanFile]) -> BTreeSet<usize> {
    let mut touched: BTreeSet<usize> = selected.iter().copied().collect();
    if piece_len == 0 {
        return touched;
    }
    for &index in selected {
        let Some(f) = files.get(index).filter(|f| f.len > 0) else {
            continue;
        };
        let Some(first) = locate(index, 0, files) else {
            continue;
        };
        let last = first + (f.len - 1);
        for abs in [first, last] {
            let Ok(piece) = u32::try_from(abs / piece_len) else {
                continue;
            };
            let spans = span(piece, piece_len, files);
            touched.extend(spans.iter().filter(|s| !s.padding).map(|s| s.file));
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(len: u64) -> SpanFile {
        SpanFile {
            len,
            padding: false,
        }
    }

    fn pad(len: u64) -> SpanFile {
        SpanFile { len, padding: true }
    }

    #[test]
    fn span_crosses_files_skips_empty_ones_and_keeps_padding() {
        // 0..10 | (empty) | pad 10..16 | 16..40, pieces of 16.
        let files = [file(10), file(0), pad(6), file(24)];
        let first = span(0, 16, &files);
        assert_eq!(first.len(), 2);
        assert_eq!((first[0].file, first[0].offset, first[0].len), (0, 0, 10));
        assert_eq!(
            (first[1].file, first[1].len, first[1].padding),
            (2, 6, true)
        );
        let second = span(1, 16, &files);
        assert_eq!(second.len(), 1);
        assert_eq!(
            (second[0].file, second[0].offset, second[0].len),
            (3, 0, 16)
        );
    }

    #[test]
    fn last_piece_is_short_and_pieces_past_the_end_are_empty() {
        let files = [file(20), file(15)];
        let last = span(2, 16, &files);
        assert_eq!(last.len(), 1);
        // Bytes 32..35 of 35 = file 1 (starting at 20) from offset 12.
        assert_eq!((last[0].file, last[0].offset, last[0].len), (1, 12, 3));
        assert!(span(3, 16, &files).is_empty());
        assert!(span(u32::MAX, MAX_PIECE_LEN, &files).is_empty());
    }

    #[test]
    fn locate_adds_the_files_before() {
        let files = [file(10), file(5)];
        assert_eq!(locate(1, 3, &files), Some(13));
        assert_eq!(locate(1, 6, &files), None, "past the file end");
        assert_eq!(locate(2, 0, &files), None, "no such file");
    }

    #[test]
    fn stamps_must_match_in_every_part() {
        let saved = Stamp {
            size: 10,
            mtime_ns: 5,
            volume: 1,
            index: 7,
        };
        assert!(stamps_match(&saved, &saved));
        for changed in [
            Stamp { size: 11, ..saved },
            Stamp {
                mtime_ns: 6,
                ..saved
            },
            Stamp { volume: 2, ..saved },
            Stamp { index: 8, ..saved },
        ] {
            assert!(!stamps_match(&saved, &changed));
        }
    }

    #[test]
    fn piece_length_is_bounded_and_the_cache_holds_two_pieces() {
        assert!(!piece_len_ok(0));
        assert!(piece_len_ok(MAX_PIECE_LEN));
        assert!(!piece_len_ok(MAX_PIECE_LEN + 1));
        assert_eq!(cache_cap(16_384), CACHE_FLOOR);
        assert_eq!(cache_cap(MAX_PIECE_LEN), 2 * MAX_PIECE_LEN);
    }

    #[test]
    fn touched_files_adds_boundary_neighbours_only() {
        // a 0..20 | b 20..40 | c 40..80 | d 80..96, pieces of 16: b shares pieces 1 and 2 with a and c.
        let files = [file(20), file(20), file(40), pad(16)];
        let touched: Vec<usize> = touched_files(&[1], 16, &files).into_iter().collect();
        assert_eq!(touched, vec![0, 1, 2]);
        let alone: Vec<usize> = touched_files(&[3], 16, &files).into_iter().collect();
        assert_eq!(alone, vec![3], "padding never adds neighbours of its own");
    }
}
