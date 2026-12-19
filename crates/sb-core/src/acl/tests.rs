use super::*;

const READ_EXECUTE: u32 = 0x0012_00a9;
const FULL_CONTROL: u32 = 0x001f_01ff;
const ACCESS_ALLOWED_OBJECT_ACE_TYPE: u8 = 0x5;
const OBJECT_AND_CONTAINER_INHERIT: u8 = 0x03;

#[test]
fn read_only_allow_is_safe_for_anyone() {
    assert!(ace_is_safe(
        ACCESS_ALLOWED_ACE_TYPE,
        0,
        READ_EXECUTE,
        || false
    ));
}

#[test]
fn every_single_write_right_needs_a_trusted_sid() {
    let rights = [
        0x0002,
        0x0004,
        0x0010,
        0x0040,
        0x0100,
        0x0001_0000,
        0x0004_0000,
        0x0008_0000,
        0x0200_0000,
        0x1000_0000,
        0x4000_0000,
    ];
    for right in rights {
        let mask = READ_EXECUTE | right;
        for ace_type in [ACCESS_ALLOWED_ACE_TYPE, ACCESS_ALLOWED_CALLBACK_ACE_TYPE] {
            assert!(!ace_is_safe(ace_type, 0, mask, || false), "{right:#x}");
            assert!(ace_is_safe(ace_type, 0, mask, || true), "{right:#x}");
        }
    }
}

#[test]
fn full_control_for_untrusted_is_unsafe_also_when_it_inherits() {
    let flags = OBJECT_AND_CONTAINER_INHERIT;
    assert!(!ace_is_safe(
        ACCESS_ALLOWED_ACE_TYPE,
        flags,
        FULL_CONTROL,
        || false
    ));
}

#[test]
fn inherit_only_and_deny_aces_grant_nothing_on_this_object() {
    let inherit_only = INHERIT_ONLY_ACE | OBJECT_AND_CONTAINER_INHERIT;
    assert!(ace_is_safe(
        ACCESS_ALLOWED_ACE_TYPE,
        inherit_only,
        FULL_CONTROL,
        || false
    ));
    for deny in DENY_ACE_TYPES {
        assert!(ace_is_safe(deny, 0, FULL_CONTROL, || false));
    }
}

#[test]
fn object_and_unknown_allow_types_with_write_fail_closed() {
    for ace_type in [ACCESS_ALLOWED_OBJECT_ACE_TYPE, 0x4, 0xB, 0x11, 0xFF] {
        assert_eq!(classify_ace(ace_type, 0, FULL_CONTROL), AceVerdict::Unsafe);
        assert!(!ace_is_safe(ace_type, 0, FULL_CONTROL, || true));
    }
    let read_object = classify_ace(ACCESS_ALLOWED_OBJECT_ACE_TYPE, 0, READ_EXECUTE);
    assert_eq!(read_object, AceVerdict::Safe);
}

#[test]
fn sid_is_only_consulted_for_a_writable_plain_allow() {
    let mut asked = false;
    let safe = ace_is_safe(ACCESS_ALLOWED_ACE_TYPE, 0, READ_EXECUTE, || {
        asked = true;
        false
    });
    assert!(safe && !asked);
}
