//! Starts the elevated helper with one UAC prompt (FR-017, contracts/helper-pipe.md §Launch).
//! `run_helper` blocks until the UAC prompt is answered: call it via `spawn_blocking`.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sb_core::api::{AppError, ErrorCode};
use sb_core::ids::is_uuid;
use sb_core::ipc::{Token, exit};
use sb_core::netplan::liveness::HELPER_IMAGE;
use tokio::time::Instant;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetExitCodeProcess, GetProcessId, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
};

use crate::pipe_security::first_unsafe;
use crate::win::{ShellExec, random_hex, shell_execute};

/// The DLL the helper loads from its own dir; checked like the exe when present.
pub const WINTUN_DLL: &str = "wintun.dll";
/// `AppError.params.reason` when the install dir could be changed by non-admins.
pub const UNSAFE_INSTALL_DIR: &str = "unsafe_install_dir";

const TOKEN_BYTES: usize = 32;
const PIPE_SUFFIX_BYTES: usize = 8;
const PIPE_PREFIX: &str = r"\\.\pipe\speedbalancer-";

#[derive(Debug, thiserror::Error)]
pub enum ElevateError {
    #[error("the UAC prompt was declined")]
    Declined,
    #[error("the install dir or helper can be changed by non-admins")]
    UnsafeInstallDir,
    #[error("launch argument is not in the expected format")]
    InvalidArgs,
    #[error("helper launch failed: {0}")]
    Launch(#[source] io::Error),
}

impl From<ElevateError> for AppError {
    fn from(err: ElevateError) -> Self {
        match err {
            ElevateError::Declined => Self::new(ErrorCode::ElevationDeclined),
            ElevateError::UnsafeInstallDir => {
                Self::new(ErrorCode::HelperFailed).with_param("reason", UNSAFE_INSTALL_DIR)
            }
            ElevateError::InvalidArgs | ElevateError::Launch(_) => {
                Self::new(ErrorCode::HelperFailed).with_param("reason", "launch_failed")
            }
        }
    }
}

/// Generated arguments of `sb-helper.exe run`. Fields are private: only `new` creates them.
/// `Debug` hides the token (it is never logged).
#[derive(Debug, Clone)]
pub struct RunArgs {
    pipe: String,
    token: Token,
    session: String,
}

impl RunArgs {
    /// New pipe name (`\\.\pipe\speedbalancer-<pid>-<16 hex>`) and 32-byte token for `session`
    /// (the app's session UUID, a log correlation id).
    pub fn new(session: &str) -> Result<Self, ElevateError> {
        let session = session.to_ascii_lowercase();
        if !is_uuid(&session) {
            return Err(ElevateError::InvalidArgs);
        }
        let suffix = random_hex(PIPE_SUFFIX_BYTES).map_err(ElevateError::Launch)?;
        let token = random_hex(TOKEN_BYTES).map_err(ElevateError::Launch)?;
        Ok(Self {
            pipe: format!("{PIPE_PREFIX}{}-{suffix}", parent_pid()),
            token: Token(token),
            session,
        })
    }

    pub fn pipe_name(&self) -> &str {
        &self.pipe
    }

    /// Goes into `hello`; never log it.
    pub fn token(&self) -> &Token {
        &self.token
    }
}

/// What the helper is asked to do.
#[derive(Debug, Clone)]
pub enum HelperCommand {
    Run(RunArgs),
    /// Undo leftovers of a crashed session, then exit.
    Restore,
}

impl HelperCommand {
    /// The command line. Every piece is generated (hex, digits, UUID), so no quoting is needed.
    fn params(&self) -> String {
        match self {
            Self::Run(a) => format!(
                "run --pipe {} --parent-pid {} --token {} --session {}",
                a.pipe,
                parent_pid(),
                a.token.0,
                a.session
            ),
            Self::Restore => "restore".to_owned(),
        }
    }
}

fn parent_pid() -> u32 {
    // SAFETY: no preconditions.
    unsafe { GetCurrentProcessId() }
}

/// The launched helper process. Holding the handle pins its PID for the whole session.
#[derive(Debug)]
pub struct ChildHandle {
    process: OwnedHandle,
    pid: u32,
}

impl ChildHandle {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// `None` while the helper runs, else its exit code. Does not block.
    pub fn exit_code(&self) -> io::Result<Option<u32>> {
        let handle = self.process.as_raw_handle();
        // SAFETY: `handle` is a live process handle owned by `self`; a 0 ms wait never blocks.
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                // SAFETY: same live handle; `code` is writable.
                if unsafe { GetExitCodeProcess(handle, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(code))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Polls every `poll` until the helper exits (`Some(code)`) or `deadline` passes (`None`).
    pub async fn exited(
        &self,
        poll: Duration,
        deadline: Option<Instant>,
    ) -> io::Result<Option<u32>> {
        loop {
            if let Some(code) = self.exit_code()? {
                return Ok(Some(code));
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(None);
            }
            tokio::time::sleep(poll).await;
        }
    }
}

/// The one mapping of a helper exit code that ended its work early to a fixed `AppError`.
pub fn exit_error(code: u32) -> AppError {
    if code == u32::from(exit::DRIVER) {
        return AppError::new(ErrorCode::DriverFailed);
    }
    if code == u32::from(exit::BUSY) {
        tracing::warn!(
            code,
            "another helper holds the single-instance lock; nothing was changed"
        );
        return AppError::new(ErrorCode::HelperFailed).with_param("reason", "helper_busy");
    }
    AppError::new(ErrorCode::HelperFailed).with_param("reason", i64::from(code))
}

/// Elevates [`HELPER_IMAGE`] from the app's own install dir (absolute path, `lpDirectory` = that
/// dir) after checking that only Administrators, SYSTEM or TrustedInstaller can change the dir,
/// the exe and `wintun.dll`. UAC declined → [`ElevateError::Declined`].
/// Blocks: call via `spawn_blocking`.
pub fn run_helper(cmd: &HelperCommand) -> Result<ChildHandle, ElevateError> {
    let dir = install_dir()?;
    let exe = dir.join(HELPER_IMAGE);
    ensure_admin_only(&dir, &exe)?;
    let params = cmd.params();
    let handle = shell_execute(&ShellExec {
        verb: "runas",
        file: &exe,
        params: Some(&params),
        dir: Some(&dir),
        mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hidden: true,
    })
    .map_err(|e| match e.raw_os_error() {
        Some(code) if code == ERROR_CANCELLED as i32 => ElevateError::Declined,
        _ => ElevateError::Launch(e),
    })?;
    if handle.is_null() {
        return Err(ElevateError::Launch(io::Error::other("no process handle")));
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS hands us ownership of this process handle.
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    // SAFETY: `handle` is the live process handle now owned by `process`.
    let pid = unsafe { GetProcessId(handle) };
    if pid == 0 {
        return Err(ElevateError::Launch(io::Error::last_os_error()));
    }
    Ok(ChildHandle { process, pid })
}

fn install_dir() -> Result<PathBuf, ElevateError> {
    let exe = std::env::current_exe().map_err(ElevateError::Launch)?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or(ElevateError::InvalidArgs)
}

fn ensure_admin_only(dir: &Path, exe: &Path) -> Result<(), ElevateError> {
    let exists = |p: &Path| p.try_exists().map_err(ElevateError::Launch);
    if !exists(exe)? {
        let missing = io::Error::from(io::ErrorKind::NotFound);
        return Err(ElevateError::Launch(missing));
    }
    let wintun = dir.join(WINTUN_DLL);
    let mut targets = vec![dir, exe];
    if exists(&wintun)? {
        targets.push(&wintun);
    }
    if let Some(path) = first_unsafe(targets) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        tracing::warn!(%name, "not elevating: writable by non-admins");
        return Err(ElevateError::UnsafeInstallDir);
    }
    Ok(())
}
