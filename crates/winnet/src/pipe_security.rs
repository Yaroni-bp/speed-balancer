//! Helper side of FR-021 (contracts/helper-pipe.md §Pipe security): elevation check, the pipe with
//! its explicit DACL, and the client PID + image checks. Blocking FFI except where noted.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, HANDLE, LocalFree, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER,
    TokenElevation, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};

use crate::acl::{SecurityAttrs, only_admins_can_write};
use crate::win::{from_wide_ptr, open_process};

/// SYSTEM full, the user read + write only (no WRITE_DAC/WRITE_OWNER); the helper's pipe has one
/// instance (first instance), the handoff pipe a few, each checking its peer's image + SID. The medium label lets the unelevated app open an elevated process's pipe.
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GRGW;;;{user})S:(ML;;NW;;;ME)";
const TOKEN_USER_BUF: usize = 256;
const MAX_PATH_UNITS: usize = 32_768;

/// True when this process runs with a full (elevated) admin token.
pub fn is_elevated() -> io::Result<bool> {
    // SAFETY: the pseudo handle of the current process needs no closing.
    let token = open_token(unsafe { GetCurrentProcess() })?;
    let mut elevation = TOKEN_ELEVATION::default();
    query_token(
        &token,
        TokenElevation,
        (&raw mut elevation).cast(),
        size_of::<TOKEN_ELEVATION>(),
    )?;
    Ok(elevation.TokenIsElevated != 0)
}

fn open_token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: `process` is a live process handle; `token` receives a handle we own.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh token handle nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

fn query_token(
    token: &OwnedHandle,
    class: TOKEN_INFORMATION_CLASS,
    out: *mut c_void,
    len: usize,
) -> io::Result<()> {
    let mut needed = 0u32;
    let len = u32::try_from(len).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `out` is writable for `len` bytes; the OS writes at most that.
    if unsafe { GetTokenInformation(token.as_raw_handle(), class, out, len, &mut needed) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The process named by `--parent-pid`, held for the whole session so its PID cannot be reused.
pub struct ClientProcess {
    process: OwnedHandle,
    pid: u32,
}

impl ClientProcess {
    pub fn open(pid: u32) -> io::Result<Self> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let process = open_process(pid, access)?;
        Ok(Self { process, pid })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_alive(&self) -> bool {
        // SAFETY: live handle owned by `self`; a 0 ms wait never blocks.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }

    /// Full Win32 image path; `None` when it is not valid UTF-16.
    pub(crate) fn image(&self) -> io::Result<Option<String>> {
        process_image(&self.process)
    }

    /// True when the process image is exactly `expected` (full path, case-insensitive, never a suffix).
    pub fn image_is(&self, expected: &Path) -> io::Result<bool> {
        let (Some(image), Some(want)) = (self.image()?, expected.to_str()) else {
            return Ok(false);
        };
        Ok(image.to_lowercase() == want.to_lowercase())
    }

    /// The process owner's SID as `S-1-…` text (from its token: under over-the-shoulder elevation
    /// the helper's own user differs).
    pub fn user_sid(&self) -> io::Result<String> {
        let token = open_token(self.process.as_raw_handle())?;
        // u64 elements keep the buffer aligned for TOKEN_USER.
        let mut buf = [0u64; TOKEN_USER_BUF / 8];
        query_token(&token, TokenUser, buf.as_mut_ptr().cast(), TOKEN_USER_BUF)?;
        // SAFETY: GetTokenInformation(TokenUser) filled `buf` with a TOKEN_USER and its SID.
        let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let mut text = ptr::null_mut();
        // SAFETY: `sid` points into `buf`; `text` receives a LocalAlloc'd string freed below.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let out = from_wide_ptr(text);
        // SAFETY: allocated by ConvertSidToStringSidW; freed once.
        unsafe { LocalFree(text.cast()) };
        Ok(out)
    }
}

/// Full Win32 image path of a process opened with `PROCESS_QUERY_LIMITED_INFORMATION`;
/// `None` when it is not valid UTF-16.
pub(crate) fn process_image(process: &OwnedHandle) -> io::Result<Option<String>> {
    let mut buf = vec![0u16; MAX_PATH_UNITS];
    let mut len = MAX_PATH_UNITS as u32;
    // SAFETY: `buf` holds `len` units; the OS writes the path and updates `len`.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16(&buf[..len as usize]).ok())
}

/// The first of `paths` that someone other than Administrators, SYSTEM or TrustedInstaller could
/// change; a descriptor we cannot read counts as unsafe.
pub(crate) fn first_unsafe<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Option<&'a Path> {
    paths
        .into_iter()
        .find(|p| !only_admins_can_write(p).unwrap_or(false))
}

/// True when `dir` and each of `files` in it can only be changed by Administrators, SYSTEM or
/// TrustedInstaller (the helper re-checks its own dir: a copied helper skips the app's check).
/// A missing file is skipped (nothing to load, and an admin-only dir keeps it from appearing).
pub fn install_dir_is_safe(dir: &Path, files: &[&str]) -> bool {
    let present: Vec<PathBuf> = files
        .iter()
        .map(|f| dir.join(f))
        .filter(|p| p.try_exists().unwrap_or(true))
        .collect();
    let paths = std::iter::once(dir).chain(present.iter().map(PathBuf::as_path));
    first_unsafe(paths).is_none()
}

/// Creates the only instance of `name`: first instance, remote clients rejected, byte mode, DACL =
/// `user_sid` (from [`ClientProcess::user_sid`]) + SYSTEM. Must run inside a tokio runtime; no blocking.
pub fn create_server(name: &str, user_sid: &str) -> io::Result<NamedPipeServer> {
    create_server_instance(name, user_sid, true, 1)
}

/// One instance of a pipe with up to `max_instances` (the app's handoff pipe, contracts/handoff-pipe.md),
/// same DACL and flags as [`create_server`]. `first` = fail if the name already exists (squatted).
pub fn create_server_instance(
    name: &str,
    user_sid: &str,
    first: bool,
    max_instances: usize,
) -> io::Result<NamedPipeServer> {
    let well_formed = user_sid.starts_with("S-1-")
        && user_sid[4..]
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-');
    if !well_formed {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let attrs = SecurityAttrs::from_sddl(&PIPE_SDDL.replace("{user}", user_sid))?;
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .max_instances(max_instances)
        .pipe_mode(PipeMode::Byte);
    // SAFETY: `attrs` outlives the call and points to valid SECURITY_ATTRIBUTES.
    unsafe { options.create_with_security_attributes_raw(name, attrs.as_ptr().cast_mut().cast()) }
}

/// PID of the process on the other end of a connected pipe.
pub fn client_pid(pipe: &NamedPipeServer) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: live pipe handle owned by `pipe`; `pid` is writable.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// Why an existing pipe could not be opened, from the raw OS code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailure {
    /// No server has created the pipe (its process is not running yet, or at all).
    NoPipe,
    /// Every instance is in use; the server runs.
    Busy,
    Other,
}

impl OpenFailure {
    pub fn of(err: &io::Error) -> Self {
        match err.raw_os_error() {
            Some(code) if code == ERROR_FILE_NOT_FOUND as i32 => Self::NoPipe,
            Some(code) if code == ERROR_PIPE_BUSY as i32 => Self::Busy,
            _ => Self::Other,
        }
    }
}

// --- Native host side (T033, contracts/handoff-pipe.md): std only, blocking, no tokio. ---

/// Opens an existing pipe for one request with `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`,
/// so the server can identify but never impersonate us. Errors keep the raw OS code.
pub fn open_pipe_client(name: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name)
}

/// PID of the server end of a connected pipe client handle.
pub fn server_process_id(pipe: &impl AsRawHandle) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: live pipe handle borrowed from `pipe`; `pid` is writable.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}
