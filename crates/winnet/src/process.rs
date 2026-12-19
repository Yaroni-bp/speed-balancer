//! Process helpers of the handoff pipe ends and the native host (contracts/handoff-pipe.md): DLL
//! search lockdown, own and peer identity from process handles, the detached app start. Blocking.

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use sb_core::handoff::peer::{peer_matches, sibling_image};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData;

use crate::pipe_security::ClientProcess;
use crate::win::{known_folder, wide};

/// Only System32 and the exe's own dir for every later DLL load; call first in `main`.
pub fn harden_dll_search() -> io::Result<()> {
    // SAFETY: takes plain flags and changes this process's DLL search order only.
    let ok = unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Full image path and token user SID of `pid`, both read from one process handle.
/// Any failed call, or a path that is not valid UTF-16, is an error (the caller treats it as a mismatch).
pub fn process_image_and_sid(pid: u32) -> io::Result<(PathBuf, String)> {
    let process = ClientProcess::open(pid)?;
    let image = process
        .image()?
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    let sid = process.user_sid()?;
    Ok((PathBuf::from(image), sid))
}

/// Why a pipe peer failed the image + SID check; [`PeerReject::as_str`] is its fixed log name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerReject {
    /// The peer's image or SID could not be read.
    Query,
    /// Another image, or another user.
    Mismatch,
}

impl PeerReject {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Mismatch => "mismatch",
        }
    }
}

/// Who we are and the one image our pipe peer may have (our sibling `peer_exe`), both from our own
/// process handle and token, never argv[0], the CWD or the environment.
pub struct PeerRule {
    sid: String,
    own_image: String,
    peer_image: String,
}

impl PeerRule {
    pub fn for_sibling(peer_exe: &str) -> io::Result<Self> {
        let (image, sid) = process_image_and_sid(std::process::id())?;
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let own_image = image.into_os_string().into_string().map_err(|_| bad())?;
        let peer_image = sibling_image(&own_image, peer_exe).ok_or_else(bad)?;
        Ok(Self {
            sid,
            own_image,
            peer_image,
        })
    }

    pub fn sid(&self) -> &str {
        &self.sid
    }

    pub fn own_image(&self) -> &str {
        &self.own_image
    }

    pub fn peer_image(&self) -> &str {
        &self.peer_image
    }

    /// Image and SID of `pid` from one handle must be our sibling running as our user; any failed
    /// call is a reject.
    pub fn check(&self, pid: u32) -> Result<(), PeerReject> {
        let (image, sid) = process_image_and_sid(pid).map_err(|_| PeerReject::Query)?;
        let image = image.to_str().ok_or(PeerReject::Query)?;
        if peer_matches(&self.peer_image, &self.sid, image, &sid) {
            Ok(())
        } else {
            Err(PeerReject::Mismatch)
        }
    }
}

/// `%LOCALAPPDATA%` from the known-folder API (not the environment).
pub fn local_app_data_dir() -> io::Result<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

/// Starts `"<exe>" <arg>` with `exe` as `lpApplicationName` (absolute, no search, no shell), no
/// inherited handles and `dir` as CWD, outside the caller's job when the job allows breakaway.
pub fn start_detached(exe: &Path, arg: &str, dir: &Path) -> io::Result<()> {
    let exe_text = exe
        .to_str()
        .filter(|s| !s.contains('"') && exe.is_absolute());
    let Some(exe_text) = exe_text else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let mut cmdline = wide(format!("\"{exe_text}\" {arg}"));
    let (app, cwd) = (wide(exe), wide(dir));
    match create_process(&app, &mut cmdline, &cwd, CREATE_BREAKAWAY_FROM_JOB) {
        // The browser's job forbids breakaway: start inside it (the app may then end with the host).
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            create_process(&app, &mut cmdline, &cwd, 0)
        }
        other => other,
    }
}

fn create_process(app: &[u16], cmdline: &mut [u16], cwd: &[u16], flags: u32) -> io::Result<()> {
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: all strings are NUL-terminated and outlive the call; `cmdline` is writable as
    // CreateProcessW requires; bInheritHandles = FALSE; `info` receives two handles closed below.
    let ok = unsafe {
        CreateProcessW(
            app.as_ptr(),
            cmdline.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            flags,
            ptr::null(),
            cwd.as_ptr(),
            &startup,
            &mut info,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fresh handles from CreateProcessW that we own; wrapping closes each once.
    drop(unsafe { OwnedHandle::from_raw_handle(info.hProcess) });
    // SAFETY: as above, for the thread handle.
    drop(unsafe { OwnedHandle::from_raw_handle(info.hThread) });
    Ok(())
}
