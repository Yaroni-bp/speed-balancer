//! Where a torrent's files land: a torrent whose files share one top folder goes straight into
//! `saveDir`; anything else (a single file too) gets its own `<saveDir>/<name>/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sb_core::names::{sanitize, split_ext, unique_name};

/// Folder names tried before giving up when other processes keep taking them.
const MAX_NAME_TRIES: usize = 1_000;

/// The folder to create for a torrent, `None` when its files already share one top folder.
/// `paths` are inspect's checked `a/b/c` paths of every file; a single file's folder is its
/// name without the extension (`Movie.mkv` → `Movie`).
pub(super) fn own_folder(multi_file: bool, name: &str, paths: &[&str]) -> Option<String> {
    if has_one_top_folder(paths) {
        return None;
    }
    let folder = if multi_file { name } else { split_ext(name).0 };
    Some(folder.to_owned())
}

fn has_one_top_folder(paths: &[&str]) -> bool {
    let mut tops = paths.iter().map(|p| p.split_once('/').map(|(top, _)| top));
    let Some(Some(first)) = tops.next() else {
        return false;
    };
    tops.all(|top| top == Some(first))
}

/// Creates `<save_dir>/<sanitized name>` (or `name (1)`, … when taken) without reusing an
/// existing folder; blocking.
pub(super) fn reserve_folder(save_dir: &Path, name: &str) -> io::Result<PathBuf> {
    let name = sanitize(name);
    let mut existing: Vec<String> = fs::read_dir(save_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    for _ in 0..MAX_NAME_TRIES {
        let candidate = unique_name(&existing, &name);
        let path = save_dir.join(&candidate);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => existing.push(candidate),
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_unless_one_top_folder() {
        let folder = |multi, paths: &[&str]| own_folder(multi, "Set", paths);
        assert_eq!(folder(true, &["Show/e1.mkv", "Show/sub/e1.srt"]), None);
        assert_eq!(folder(true, &["Show/e1.mkv"]), None, "one file in a folder");
        let set = Some("Set".to_owned());
        assert_eq!(folder(true, &["e1.mkv", "e2.mkv"]), set, "all at root");
        assert_eq!(folder(true, &["docs/readme.txt", "data.bin"]), set, "mixed");
        assert_eq!(folder(true, &["A/x", "B/y"]), set, "two top folders");
        assert_eq!(folder(true, &["only.bin"]), set, "one file at the root");
        assert_eq!(folder(true, &[]), set);
    }

    #[test]
    fn single_file_folder_drops_the_extension() {
        let movie = own_folder(false, "Movie.mkv", &["Movie.mkv"]);
        assert_eq!(movie.as_deref(), Some("Movie"));
        let dotted = own_folder(false, "My.Show.2020.mkv", &["My.Show.2020.mkv"]);
        assert_eq!(dotted.as_deref(), Some("My.Show.2020"));
        let bare = own_folder(false, "README", &["README"]);
        assert_eq!(bare.as_deref(), Some("README"));
        let hidden = own_folder(false, ".nfo", &[".nfo"]);
        assert_eq!(hidden.as_deref(), Some(".nfo"));
    }

    #[test]
    fn reserved_folder_is_new_numbered_and_sanitized() {
        let base = std::env::temp_dir().join(format!("sb-layout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("Set")).unwrap();
        let first = reserve_folder(&base, "Set").unwrap();
        assert_eq!(first, base.join("Set (1)"));
        let cleaned = reserve_folder(&base, "a:b?").unwrap();
        assert_eq!(cleaned, base.join("a_b_"));
        fs::write(base.join("Movie"), b"a file").unwrap();
        let beside_file = reserve_folder(&base, "Movie").unwrap();
        assert_eq!(beside_file, base.join("Movie (1)"));
        assert!(first.is_dir() && cleaned.is_dir());
        fs::remove_dir_all(&base).unwrap();
    }
}
