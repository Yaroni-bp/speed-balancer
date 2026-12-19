//! "Only Administrators, SYSTEM or TrustedInstaller can change this" for what an elevated process
//! loads or reads (SECURITY.md R1/R2). Reads the ACL; the rule is `sb_core::acl::ace_is_safe`.

use std::ffi::c_void;
use std::io;
use std::path::Path;
use std::ptr;

use sb_core::acl::ace_is_safe;
use windows_sys::Win32::Foundation::{HANDLE, LocalFree, NO_ERROR};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    GetNamedSecurityInfoW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};

use crate::win::{wide, win_err};

const TRUSTED_INSTALLER_SID: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// True when the owner and every write-granting ACE of `path` belong to Administrators, SYSTEM
/// or TrustedInstaller. A null DACL, or an allow ACE we cannot read, fails closed.
pub(crate) fn only_admins_can_write(path: &Path) -> io::Result<bool> {
    Descriptor::read(path)?.admin_only()
}

/// Same rule on an open handle (opened with `READ_CONTROL`), so the object checked is the one used.
pub(crate) fn handle_admin_only(handle: HANDLE) -> io::Result<bool> {
    Descriptor::from_handle(handle)?.admin_only()
}

/// Owner + DACL of a file object; the descriptor is freed on drop.
struct Descriptor {
    owner: PSID,
    dacl: *mut ACL,
    sd: PSECURITY_DESCRIPTOR,
}

impl Descriptor {
    fn empty() -> Self {
        Self {
            owner: ptr::null_mut(),
            dacl: ptr::null_mut(),
            sd: ptr::null_mut(),
        }
    }

    fn read(path: &Path) -> io::Result<Self> {
        let name = wide(path);
        let mut d = Self::empty();
        // SAFETY: `name` is NUL-terminated; the out-pointers point into `d`, which owns the result.
        let rc = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut d.owner,
                ptr::null_mut(),
                &mut d.dacl,
                ptr::null_mut(),
                &mut d.sd,
            )
        };
        d.check(rc)
    }

    fn from_handle(handle: HANDLE) -> io::Result<Self> {
        let mut d = Self::empty();
        // SAFETY: `handle` is a live file handle of the caller; the out-pointers point into `d`.
        let rc = unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut d.owner,
                ptr::null_mut(),
                &mut d.dacl,
                ptr::null_mut(),
                &mut d.sd,
            )
        };
        d.check(rc)
    }

    fn check(self, rc: u32) -> io::Result<Self> {
        if rc != NO_ERROR {
            return Err(win_err(rc));
        }
        Ok(self)
    }

    fn admin_only(&self) -> io::Result<bool> {
        let trusted = TrustedSids::new()?;
        if self.dacl.is_null() || !trusted.contains(self.owner) {
            return Ok(false);
        }
        // SAFETY: `dacl` points into the descriptor, which `self` keeps alive.
        let count = unsafe { (*self.dacl).AceCount };
        for index in 0..u32::from(count) {
            let mut ace: *mut c_void = ptr::null_mut();
            // SAFETY: `index` < AceCount of a valid ACL; GetAce returns a pointer into it.
            if unsafe { GetAce(self.dacl, index, &mut ace) } == 0 {
                return Ok(false);
            }
            if !ace_ok(ace.cast(), &trusted) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn ace_ok(ace: *const ACE_HEADER, trusted: &TrustedSids) -> bool {
    // SAFETY: every ACE starts with an ACE_HEADER.
    let header = unsafe { &*ace };
    // SAFETY: every standard ACE type stores its access mask right after the header.
    let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
    // The SID closure runs only for plain/callback allow ACEs, whose SID starts at `SidStart`.
    let sid = (&raw const allowed.SidStart).cast_mut().cast();
    ace_is_safe(header.AceType, header.AceFlags, allowed.Mask, || {
        trusted.contains(sid)
    })
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by Get(Named)SecurityInfo with LocalAlloc; freed once (null is allowed).
        unsafe { LocalFree(self.sd) };
    }
}

/// `SECURITY_ATTRIBUTES` built from an SDDL string this crate generates; freed on drop.
pub(crate) struct SecurityAttrs {
    attrs: SECURITY_ATTRIBUTES,
}

impl SecurityAttrs {
    pub(crate) fn from_sddl(sddl: &str) -> io::Result<Self> {
        let text = wide(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `text` is NUL-terminated; on success `sd` is a LocalAlloc'd descriptor freed in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        Ok(Self { attrs })
    }

    /// Valid while `self` lives; Win32 only reads through it.
    pub(crate) fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
        &raw const self.attrs
    }
}

impl Drop for SecurityAttrs {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW; freed once.
        unsafe { LocalFree(self.attrs.lpSecurityDescriptor) };
    }
}

struct TrustedSids {
    trusted_installer: PSID,
}

impl TrustedSids {
    fn new() -> io::Result<Self> {
        let text = wide(TRUSTED_INSTALLER_SID);
        let mut sid: PSID = ptr::null_mut();
        // SAFETY: `text` is a NUL-terminated SID string; the result is freed in Drop.
        if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            trusted_installer: sid,
        })
    }

    fn contains(&self, sid: PSID) -> bool {
        if sid.is_null() {
            return false;
        }
        // SAFETY: `sid` is a valid SID inside a live descriptor or ACL; both checks only read it.
        unsafe {
            IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || EqualSid(sid, self.trusted_installer) != 0
        }
    }
}

impl Drop for TrustedSids {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW with LocalAlloc; freed once.
        unsafe { LocalFree(self.trusted_installer) };
    }
}
