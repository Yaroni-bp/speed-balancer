//! Open a downloaded file or its folder (FR-012). Blocks on the shell: call via `spawn_blocking`.

use std::io;
use std::path::Path;

use sb_core::input::is_local_abs_path;
use windows_sys::Win32::UI::Shell::SEE_MASK_NOASYNC;

use crate::win::{ShellExec, shell_execute};

/// Opens `path` (a stored file path, or the folder itself for "open folder") with its default
/// handler. The path is the only thing passed: it goes in `lpFile` as one argument, and no command
/// line is built. URLs, UNC/device and relative paths are `InvalidInput`; a missing path is `NotFound`.
/// Blocks: call via `spawn_blocking`.
pub fn open(path: &Path) -> io::Result<()> {
    let local = path.to_str().is_some_and(is_local_abs_path);
    if !local {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    if !path.try_exists()? {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    shell_open(path)
}

const SETTINGS_SCHEME: &str = "ms-settings:";

/// Opens a Windows Settings page (`ms-settings:<page>`, page = ASCII letters/digits/`-` only).
/// The caller passes a constant; anything else is `InvalidInput`. Blocks: call via `spawn_blocking`.
pub fn open_settings_page(uri: &str) -> io::Result<()> {
    let page = uri.strip_prefix(SETTINGS_SCHEME).unwrap_or_default();
    let plain = !page.is_empty() && page.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !plain {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    shell_open(Path::new(uri))
}

/// The default `open` verb on an already checked `file`, with no parameters or directory.
fn shell_open(file: &Path) -> io::Result<()> {
    shell_execute(&ShellExec {
        verb: "open",
        file,
        params: None,
        dir: None,
        mask: SEE_MASK_NOASYNC,
        hidden: false,
    })?;
    Ok(())
}
