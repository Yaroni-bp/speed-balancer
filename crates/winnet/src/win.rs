//! Crate-private FFI helpers: wide strings, GUID text, OS randomness, COM scope, ShellExecuteExW,
//! process handles and known folders.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS,
};
use windows_sys::Win32::UI::Shell::{
    KF_FLAG_DEFAULT, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL,
};
use windows_sys::core::GUID;

/// NUL-terminated UTF-16 for Win32 `PCWSTR` arguments.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Reads a NUL-terminated UTF-16 string; null gives an empty string.
pub(crate) fn from_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    // SAFETY: `p` is a NUL-terminated string from the OS; we stop at the terminator.
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: the `len` units before the terminator were just read as valid memory.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

pub(crate) fn win_err(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

/// `OpenProcess` with exactly `access` (callers keep their own minimal rights); the handle is owned
/// and closed on drop. The error is the OS error of the failed call.
pub(crate) fn open_process(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<OwnedHandle> {
    // SAFETY: plain OpenProcess; a non-null result is owned below.
    let raw = unsafe { OpenProcess(access, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh process handle nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// A known folder's path from the shell API (never the environment).
pub(crate) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut raw = ptr::null_mut();
    // SAFETY: on success `raw` is a CoTaskMem string, freed below in every case.
    let hr = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, ptr::null_mut(), &mut raw) };
    let dir = from_wide_ptr(raw);
    // SAFETY: freeing the buffer SHGetKnownFolderPath allocated (null is allowed).
    unsafe { CoTaskMemFree(raw.cast()) };
    if hr < 0 {
        return Err(io::Error::from_raw_os_error(hr));
    }
    Ok(PathBuf::from(dir))
}

/// GUID fields as one number (the order of the textual form).
pub(crate) fn guid_u128(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> u128 {
    (u128::from(data1) << 96)
        | (u128::from(data2) << 80)
        | (u128::from(data3) << 64)
        | u128::from(u64::from_be_bytes(data4))
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` in lowercase: the `ChannelId` format.
pub(crate) fn format_guid(v: u128) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:04x}-{:012x}}}",
        v >> 96,
        (v >> 80) & 0xffff,
        (v >> 64) & 0xffff,
        (v >> 48) & 0xffff,
        v & 0xffff_ffff_ffff
    )
}

/// `len` bytes from the OS CSPRNG (`BCryptGenRandom`), as lowercase hex.
pub(crate) fn random_hex(len: usize) -> io::Result<String> {
    let mut buf = vec![0u8; len];
    let size = u32::try_from(len).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `buf` is writable for `size` bytes; a null algorithm handle is valid with SYSTEM_PREFERRED_RNG.
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            buf.as_mut_ptr(),
            size,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other("BCryptGenRandom failed"));
    }
    Ok(buf.iter().fold(String::with_capacity(len * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// STA scope that ShellExecuteExW and WIC need; balanced on drop. A thread already in the MTA is used as is.
pub(crate) struct ComScope {
    initialized: bool,
}

impl ComScope {
    pub(crate) fn enter() -> Self {
        // SAFETY: plain COM initialization of the current thread; balanced in Drop when it succeeds.
        let hr = unsafe {
            CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        // S_OK and S_FALSE both need a matching uninit; RPC_E_CHANGED_MODE (MTA thread) does not.
        Self {
            initialized: hr >= 0,
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: matches the successful CoInitializeEx in `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// One ShellExecuteExW call. `params` is built only by this crate, never from user input.
pub(crate) struct ShellExec<'a> {
    pub verb: &'a str,
    pub file: &'a Path,
    pub params: Option<&'a str>,
    pub dir: Option<&'a Path>,
    pub mask: u32,
    /// Start without a window (the helper would otherwise show a console for the whole session).
    pub hidden: bool,
}

/// Our own foreground window, so the UAC prompt and shell dialogs come up in front of it.
fn own_foreground_window() -> HWND {
    // SAFETY: plain window queries; the PID out-param is a local.
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == GetCurrentProcessId() {
            hwnd
        } else {
            ptr::null_mut()
        }
    }
}

/// Runs the request; returns `hProcess` (null unless `SEE_MASK_NOCLOSEPROCESS` started a process).
/// Errors carry the Win32 code, e.g. `ERROR_CANCELLED` when the UAC prompt is declined.
pub(crate) fn shell_execute(req: &ShellExec<'_>) -> io::Result<HANDLE> {
    let verb = wide(req.verb);
    let file = wide(req.file);
    let params = req.params.map(wide);
    let dir = req.dir.map(wide);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: req.mask,
        hwnd: own_foreground_window(),
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: params.as_ref().map_or(ptr::null(), |p| p.as_ptr()),
        lpDirectory: dir.as_ref().map_or(ptr::null(), |d| d.as_ptr()),
        nShow: if req.hidden { SW_HIDE } else { SW_SHOWNORMAL },
        ..Default::default()
    };
    let _com = ComScope::enter();
    // SAFETY: `info` and every string it points to outlive the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.hProcess)
}
