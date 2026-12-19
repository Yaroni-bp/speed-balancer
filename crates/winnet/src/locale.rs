//! The user's Windows display locale, for the first-run UI language (FR-027).

use std::ptr;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

use crate::win::wide;

const INTERNATIONAL_KEY: &str = r"Control Panel\International";
const LOCALE_VALUE: &str = "LocaleName";
/// Locale names are at most 85 UTF-16 units (LOCALE_NAME_MAX_LENGTH).
const MAX_LOCALE_UNITS: usize = 85;

/// The locale name like `uk-UA`, or `None` when it cannot be read.
pub fn user_locale() -> Option<String> {
    let key = wide(INTERNATIONAL_KEY);
    let value = wide(LOCALE_VALUE);
    let mut buf = [0u16; MAX_LOCALE_UNITS + 1];
    let mut bytes = u32::try_from(size_of_val(&buf)).ok()?;
    // SAFETY: key/value are NUL-terminated; `buf` is writable for `bytes` bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let units = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..units]))
}
