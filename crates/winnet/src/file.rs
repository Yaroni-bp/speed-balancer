//! File helpers for downloads: identity (volume serial + index), sparse flag, Mark-of-the-Web.
//! Each call is one short FFI or file write; async callers run them via `spawn_blocking`.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// `FSCTL_SET_SPARSE` from winioctl.h (the `Win32_System_Ioctl` feature is not enabled in this crate).
const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
const ZONE_STREAM_SUFFIX: &str = ":Zone.Identifier";

/// `(volume serial, file index)` of an open file; stable across renames on the same volume.
pub fn identity(file: &File) -> io::Result<(u64, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is owned by `file` and stays open for the call; `info` is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

/// Marks an open file sparse, so preallocating it reserves no disk blocks.
pub fn set_sparse(file: &File) -> io::Result<()> {
    let mut returned = 0u32;
    // SAFETY: synchronous handle owned by `file`; FSCTL_SET_SPARSE takes no buffers.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            ptr::null(),
            0,
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Writes `content` as the file's `Zone.Identifier` stream. std's default share mode
/// (read + write + delete) lets this run while the download still holds the file open.
pub fn write_zone_identifier(path: &Path, content: &str) -> io::Result<()> {
    let mut stream = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(zone_stream(path))?;
    stream.write_all(content.as_bytes())?;
    stream.flush()
}

fn zone_stream(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(ZONE_STREAM_SUFFIX);
    PathBuf::from(name)
}
