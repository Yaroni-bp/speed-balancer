//! Pure ACE safety rule behind "only Administrators, SYSTEM or TrustedInstaller can change this"
//! (SECURITY.md R1/R2). winnet reads the raw ACEs; this decides what each one means.

#[cfg(test)]
mod tests;

/// ACE types and flags (winnt.h).
pub const ACCESS_ALLOWED_ACE_TYPE: u8 = 0x0;
pub const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 0x9;
/// Plain, object, callback and callback-object deny ACEs.
pub const DENY_ACE_TYPES: [u8; 4] = [0x1, 0x6, 0xA, 0xC];
pub const INHERIT_ONLY_ACE: u8 = 0x08;

/// File rights that let a holder change content, add children, rename, delete or rewrite the ACL.
pub const WRITE_RIGHTS: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_DELETE_CHILD
    | FILE_WRITE_ATTRIBUTES
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | MAXIMUM_ALLOWED
    | GENERIC_ALL
    | GENERIC_WRITE;
const FILE_WRITE_DATA: u32 = 0x0002;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_WRITE_EA: u32 = 0x0010;
const FILE_DELETE_CHILD: u32 = 0x0040;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const DELETE: u32 = 0x0001_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

/// What one ACE means for "only trusted principals can write".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AceVerdict {
    /// Grants no write right to anyone on this object.
    Safe,
    /// A plain allow ACE that grants a write right: safe only if its SID is trusted.
    /// Only these two types keep the SID right after the mask, so only they reach this verdict.
    TrustedSidRequired,
    /// Grants a write right in a form whose trustee cannot be checked (object or unknown type).
    Unsafe,
}

/// Classifies an ACE from its header type, header flags and access mask.
pub fn classify_ace(ace_type: u8, flags: u8, mask: u32) -> AceVerdict {
    let inherit_only = flags & INHERIT_ONLY_ACE != 0;
    if inherit_only || DENY_ACE_TYPES.contains(&ace_type) || mask & WRITE_RIGHTS == 0 {
        return AceVerdict::Safe;
    }
    match ace_type {
        ACCESS_ALLOWED_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_ACE_TYPE => {
            AceVerdict::TrustedSidRequired
        }
        _ => AceVerdict::Unsafe,
    }
}

/// The whole rule: `sid_trusted` is asked only for a [`AceVerdict::TrustedSidRequired`] ACE.
pub fn ace_is_safe(ace_type: u8, flags: u8, mask: u32, sid_trusted: impl FnOnce() -> bool) -> bool {
    match classify_ace(ace_type, flags, mask) {
        AceVerdict::Safe => true,
        AceVerdict::TrustedSidRequired => sid_trusted(),
        AceVerdict::Unsafe => false,
    }
}
