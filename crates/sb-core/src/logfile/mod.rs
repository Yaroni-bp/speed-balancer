//! Size-rotating log file (`app.log`, `app.log.1`, `app.log.2`), std only (ARCHITECTURE D13).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Production limits: 10 MB per file, 3 files.
pub const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const LOG_KEEP_FILES: u32 = 3;

/// Appends to `<dir>/<name>`; when the next write would pass `max_bytes`, shifts
/// `name` → `name.1` → … and drops the oldest, so at most `keep` files exist.
pub struct RotatingWriter {
    base: PathBuf,
    max_bytes: u64,
    keep: u32,
    file: File,
    size: u64,
}

impl RotatingWriter {
    pub fn new(dir: &Path, name: &str, max_bytes: u64, keep: u32) -> io::Result<Self> {
        if max_bytes == 0 || keep == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "limits must be > 0",
            ));
        }
        fs::create_dir_all(dir)?;
        let base = dir.join(name);
        let file = open_append(&base)?;
        let size = file.metadata()?.len();
        Ok(Self {
            base,
            max_bytes,
            keep,
            file,
            size,
        })
    }

    fn numbered(&self, n: u32) -> PathBuf {
        let mut path = self.base.clone().into_os_string();
        path.push(format!(".{n}"));
        PathBuf::from(path)
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file.flush()?;
        if self.keep == 1 {
            // Truncate in place: a deleted-but-open file blocks re-creating its name on Windows.
            self.file = File::create(&self.base)?;
        } else {
            remove_if_exists(&self.numbered(self.keep - 1))?;
            for n in (1..self.keep - 1).rev() {
                rename_if_exists(&self.numbered(n), &self.numbered(n + 1))?;
            }
            rename_if_exists(&self.base, &self.numbered(1))?;
            self.file = open_append(&self.base)?;
        }
        self.size = 0;
        Ok(())
    }
}

impl Write for RotatingWriter {
    /// Writes at most what fits in the current file; `write_all` continues in the next one.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.size > 0 && self.size + buf.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let room = usize::try_from(self.max_bytes - self.size).unwrap_or(usize::MAX);
        let written = self.file.write(&buf[..buf.len().min(room)])?;
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn rename_if_exists(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-core-log-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn log_files(dir: &Path) -> Vec<(String, u64)> {
        let mut files: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .map(|e| {
                (
                    e.file_name().into_string().unwrap(),
                    e.metadata().unwrap().len(),
                )
            })
            .collect();
        files.sort();
        files
    }

    #[test]
    fn keeps_at_most_keep_files_of_at_most_max_bytes() {
        let dir = scratch_dir("rotate");
        let mut log = RotatingWriter::new(&dir, "app.log", 100, 3).unwrap();
        for i in 0..50 {
            writeln!(log, "line {i:03} {}", "x".repeat(20)).unwrap();
        }
        log.write_all(&[b'y'; 350]).unwrap();
        log.flush().unwrap();
        let files = log_files(&dir);
        let names: Vec<_> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["app.log", "app.log.1", "app.log.2"]);
        assert!(files.iter().all(|(_, len)| *len <= 100), "{files:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn single_file_mode_truncates_by_restarting() {
        let dir = scratch_dir("single");
        let mut log = RotatingWriter::new(&dir, "helper.log", 10, 1).unwrap();
        log.write_all(b"0123456789abc").unwrap();
        assert_eq!(log_files(&dir), [("helper.log".to_owned(), 3)]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
