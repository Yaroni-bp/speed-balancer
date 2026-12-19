//! The app's own "start with Windows" entry (L07, ARCHITECTURE §15.5): exactly four functions on
//! fixed HKCU keys and one value name. No generic registry access; StartupApproved is only read.
//! Each call blocks briefly: async callers run them via `spawn_blocking`.

use std::io;
use std::ptr;

use sb_core::api::AutostartApproval;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
    RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW,
};

use crate::win::{wide, win_err};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "SpeedBalancer";
/// Read cap for the Run value: a quoted long path plus the flag fits; anything larger is not ours.
const MAX_RUN_UNITS: usize = 2_048;
/// StartupApproved data is 12 bytes; a little slack for future layouts.
const MAX_APPROVED_BYTES: usize = 64;

/// The Run value's text, `None` when absent. A value that is not `REG_SZ` (incl. `REG_EXPAND_SZ`),
/// longer than the cap or not valid UTF-16 reads as `Some("")`: present, and always needing a rewrite.
pub fn read_own() -> io::Result<Option<String>> {
    let mut buf = vec![0u16; MAX_RUN_UNITS + 1];
    let mut bytes = byte_len(buf.len() * size_of::<u16>())?;
    let mut kind: REG_VALUE_TYPE = 0;
    let (key, value) = (wide(RUN_KEY), wide(VALUE_NAME));
    // SAFETY: key/value are NUL-terminated; `buf` is writable for `bytes` bytes; `kind` is a local.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match rc {
        ERROR_SUCCESS if kind == REG_SZ => Ok(Some(decode(&buf, bytes))),
        ERROR_SUCCESS | ERROR_UNSUPPORTED_TYPE | ERROR_MORE_DATA => Ok(Some(String::new())),
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(win_err(code)),
    }
}

/// Sets the Run value to `command` as `REG_SZ` (never `REG_EXPAND_SZ`). The Run key is opened, not created.
pub fn write_own(command: &str) -> io::Result<()> {
    if command.contains('\0') {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let data = wide(command);
    let size = byte_len(data.len() * size_of::<u16>())?;
    let key = RunKey::open_for_write()?;
    let value = wide(VALUE_NAME);
    // SAFETY: open key handle; `data` is NUL-terminated UTF-16 of exactly `size` bytes.
    let rc =
        unsafe { RegSetValueExW(key.0, value.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), size) };
    check(rc)
}

/// Deletes the Run value; an absent value (or key) counts as success.
pub fn delete_own() -> io::Result<()> {
    let (key, value) = (wide(RUN_KEY), wide(VALUE_NAME));
    // SAFETY: key/value are NUL-terminated strings that outlive the call.
    let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) };
    match rc {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => check(code),
    }
}

/// Windows "Startup apps" state of our entry (read only). Missing, unreadable or odd-typed data is
/// approved: fail open to the user's own choice (ARCHITECTURE §8).
pub fn approval() -> io::Result<AutostartApproval> {
    let mut buf = [0u8; MAX_APPROVED_BYTES];
    let mut bytes = byte_len(buf.len())?;
    let (key, value) = (wide(APPROVED_KEY), wide(VALUE_NAME));
    // SAFETY: key/value are NUL-terminated; `buf` is writable for `bytes` bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if rc != ERROR_SUCCESS {
        return Ok(AutostartApproval::Approved);
    }
    let len = usize::try_from(bytes).map_or(0, |n| n.min(buf.len()));
    Ok(sb_core::autostart::decode_approval(&buf[..len]))
}

/// HKCU Run opened with `KEY_SET_VALUE` only; closed on drop.
struct RunKey(HKEY);

impl RunKey {
    fn open_for_write() -> io::Result<Self> {
        let key = wide(RUN_KEY);
        let mut handle: HKEY = ptr::null_mut();
        // SAFETY: `key` is NUL-terminated; `handle` receives the opened key, closed in `Drop`.
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut handle,
            )
        };
        check(rc)?;
        Ok(Self(handle))
    }
}

impl Drop for RunKey {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful RegOpenKeyExW and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(rc: u32) -> io::Result<()> {
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(win_err(rc))
    }
}

fn byte_len(n: usize) -> io::Result<u32> {
    u32::try_from(n).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

/// UTF-16 data up to the first NUL; invalid UTF-16 becomes "" (needs a rewrite) instead of a lossy path.
fn decode(buf: &[u16], bytes: u32) -> String {
    let units = usize::try_from(bytes)
        .map_or(0, |b| b / size_of::<u16>())
        .min(buf.len());
    let text = &buf[..units];
    let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
    String::from_utf16(&text[..end]).unwrap_or_default()
}
