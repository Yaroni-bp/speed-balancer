//! `%ProgramData%\SpeedBalancer` for the elevated helper (helper-pipe.md §Snapshot, SECURITY R2): checks
//! run on handles opened with `FILE_FLAG_OPEN_REPARSE_POINT`, never on paths. Blocking file calls.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use sb_core::netplan::{MAX_SNAPSHOT_BYTES, Snapshot};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION,
    GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_ALWAYS, CreateDirectoryW, CreateFileW, DeleteFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_ALWAYS, OPEN_EXISTING,
    READ_CONTROL,
};

use crate::acl::{SecurityAttrs, handle_admin_only};
use crate::leftovers::snapshot_path;
use crate::win::wide;

/// The installer's DACL (helper-pipe.md): SYSTEM + Administrators full, Users read, not inherited.
/// OI|CI so the snapshot and logs created inside get the same ACEs.
const DIR_SDDL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
/// Owner only (DACL inherited from the dir): an explicit owner keeps the check passing even when
/// the "default owner = object creator" policy is set.
const CHILD_SDDL: &str = "O:BA";
const SNAPSHOT_TMP: &str = "netstate.json.tmp";
const LOGS_DIR: &str = "logs";
const LOCK_FILE: &str = "helper.lock";
/// SYSTEM + Administrators only, not inherited: a user who could open the lock file first with
/// share 0 would block every helper.
const LOCK_SDDL: &str = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";
const SHARED: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;
/// Exclusive: data access with share 0 conflicts with every other data open of the file.
const EXCLUSIVE: u32 = 0;

#[derive(Debug, thiserror::Error)]
pub enum StateDirError {
    /// Owner, DACL, reparse point or object type check failed (helper exit 13).
    #[error("state dir is unsafe: {0}")]
    Unsafe(&'static str),
    /// The snapshot file is not a valid v1 snapshot.
    #[error("snapshot is invalid")]
    Invalid,
    #[error("state dir I/O failed: {0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
}

/// Proof that this process is the only helper; keep it for the process lifetime.
pub struct HelperLock {
    _handle: OwnedHandle,
}

/// The verified state dir. Holding it keeps the directory from being renamed or replaced.
pub struct StateDir {
    path: PathBuf,
    snapshot: PathBuf,
    handle: OwnedHandle,
}

impl StateDir {
    /// Opens (creating it with the installer's DACL if missing) and verifies the dir.
    pub fn open() -> Result<Self, StateDirError> {
        let snapshot = snapshot_path()?;
        let path = snapshot
            .parent()
            .ok_or(StateDirError::Unsafe("no parent"))?
            .to_path_buf();
        create_dir(&path, DIR_SDDL)?;
        let handle = open_checked(&path, Kind::Dir)?;
        Ok(Self {
            path,
            snapshot,
            handle,
        })
    }

    /// Re-checks the held directory handle; called before every read or write.
    pub fn verify(&self) -> Result<(), StateDirError> {
        check_handle(&self.handle, Kind::Dir)
    }

    /// The crash snapshot, if one exists: at most 64 KiB + 1 bytes read through the checked handle.
    pub fn read_snapshot(&self) -> Result<Option<Snapshot>, StateDirError> {
        self.verify()?;
        let file = match open_checked(&self.snapshot, Kind::File) {
            Ok(handle) => File::from(handle),
            Err(StateDirError::Io(e)) if is_missing(&e) => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(MAX_SNAPSHOT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Snapshot::parse(&bytes)
            .map(Some)
            .map_err(|_| StateDirError::Invalid)
    }

    /// Temp file + flush + `MoveFileExW` replace, so a crash leaves the old or the new file.
    pub fn write_snapshot(&self, snapshot: &Snapshot) -> Result<(), StateDirError> {
        let bytes = snapshot.encode().map_err(|_| StateDirError::Invalid)?;
        self.verify()?;
        let tmp = self.path.join(SNAPSHOT_TMP);
        let mut file = File::from(create_child_file(&tmp)?);
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        let (from, to) = (wide(&tmp), wide(&self.snapshot));
        let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
        // SAFETY: both paths are NUL-terminated UTF-16 that outlive the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }

    /// Removes the snapshot after a successful restore; a missing file is fine.
    pub fn delete_snapshot(&self) -> Result<(), StateDirError> {
        self.verify()?;
        let name = wide(&self.snapshot);
        // SAFETY: `name` is NUL-terminated UTF-16 that outlives the call.
        if unsafe { DeleteFileW(name.as_ptr()) } == 0 {
            let err = io::Error::last_os_error();
            if !is_missing(&err) {
                return Err(err.into());
            }
        }
        Ok(())
    }

    /// The single-helper lock: `helper.lock` opened with share 0 and held until the process exits
    /// (the kernel releases it on any exit). `Ok(None)` when another process holds it.
    pub fn try_lock(&self) -> Result<Option<HelperLock>, StateDirError> {
        self.verify()?;
        let attrs = SecurityAttrs::from_sddl(LOCK_SDDL)?;
        let spec = OpenSpec {
            // Data access is what makes share 0 exclusive; metadata-only opens skip the check.
            access: READ_CONTROL | FILE_READ_ATTRIBUTES | GENERIC_READ | GENERIC_WRITE,
            disposition: OPEN_ALWAYS,
            share: EXCLUSIVE,
            flags: FILE_ATTRIBUTE_NORMAL,
        };
        let handle = match create_file(&self.path.join(LOCK_FILE), &spec, attrs.as_ptr()) {
            Ok(h) => h,
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        check_handle(&handle, Kind::File)?;
        Ok(Some(HelperLock { _handle: handle }))
    }

    /// `<dir>\logs`, created if missing and verified like the dir itself.
    pub fn logs_dir(&self) -> Result<PathBuf, StateDirError> {
        self.verify()?;
        let logs = self.path.join(LOGS_DIR);
        create_dir(&logs, CHILD_SDDL)?;
        open_checked(&logs, Kind::Dir)?;
        Ok(logs)
    }
}

fn is_missing(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(c)
        if c == ERROR_FILE_NOT_FOUND as i32 || c == ERROR_PATH_NOT_FOUND as i32)
}

/// Creates `path` with `sddl` unless it exists (an existing one is checked by the caller).
fn create_dir(path: &Path, sddl: &str) -> Result<(), StateDirError> {
    let attrs = SecurityAttrs::from_sddl(sddl)?;
    let name = wide(path);
    // SAFETY: `name` and `attrs` outlive the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), attrs.as_ptr()) } == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(err.into());
        }
    }
    Ok(())
}

/// Opens without following reparse points, then checks the object behind the handle.
fn open_checked(path: &Path, kind: Kind) -> Result<OwnedHandle, StateDirError> {
    let (access, flags) = match kind {
        Kind::Dir => (
            READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_FLAG_BACKUP_SEMANTICS,
        ),
        Kind::File => (READ_CONTROL | FILE_READ_ATTRIBUTES | GENERIC_READ, 0),
    };
    let spec = OpenSpec {
        access,
        disposition: OPEN_EXISTING,
        share: SHARED,
        flags,
    };
    let handle = create_file(path, &spec, ptr::null())?;
    check_handle(&handle, kind)?;
    Ok(handle)
}

fn create_child_file(path: &Path) -> Result<OwnedHandle, StateDirError> {
    let attrs = SecurityAttrs::from_sddl(CHILD_SDDL)?;
    let spec = OpenSpec {
        access: READ_CONTROL | FILE_READ_ATTRIBUTES | GENERIC_WRITE,
        disposition: CREATE_ALWAYS,
        share: SHARED,
        flags: FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH,
    };
    let handle = create_file(path, &spec, attrs.as_ptr())?;
    check_handle(&handle, Kind::File)?;
    Ok(handle)
}

/// `CreateFileW` arguments that differ between the opens.
struct OpenSpec {
    access: u32,
    disposition: u32,
    share: u32,
    flags: u32,
}

fn create_file(
    path: &Path,
    spec: &OpenSpec,
    attrs: *const SECURITY_ATTRIBUTES,
) -> io::Result<OwnedHandle> {
    let name = wide(path);
    // Never FILE_SHARE_DELETE: nobody can rename or delete the object while we hold it.
    // SAFETY: `name` is NUL-terminated; `attrs` is null or points to live attributes.
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            spec.access,
            spec.share,
            attrs,
            spec.disposition,
            spec.flags | FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a valid handle that nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Object type, no reparse point, a single link for files, and an admin-only owner + DACL.
fn check_handle(handle: &OwnedHandle, kind: Kind) -> Result<(), StateDirError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live handle; `info` is writable.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let attrs = info.dwFileAttributes;
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(StateDirError::Unsafe("reparse point"));
    }
    let is_dir = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
    if is_dir != (kind == Kind::Dir) || (kind == Kind::File && info.nNumberOfLinks != 1) {
        return Err(StateDirError::Unsafe("object type"));
    }
    if !handle_admin_only(handle.as_raw_handle())? {
        return Err(StateDirError::Unsafe("owner or DACL"));
    }
    Ok(())
}
