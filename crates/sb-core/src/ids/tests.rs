use super::*;
use crate::netplan::TUN_GUID;

const TUN_GUID_VALUE: u128 = 0x6c2b_1e0a_5f3d_4a8e_9b27_3d41_c8e5_a9f0;

#[test]
fn uuid_accepts_lowercase_hyphenated_only() {
    assert!(is_uuid("0a1b2c3d-0000-4000-8000-000000000000"));
    assert!(!is_uuid("0A1B2C3D-0000-4000-8000-000000000000"));
    assert!(!is_uuid("../../etc/passwd"));
    assert!(!is_uuid("0a1b2c3d00000-4000-8000-000000000000"));
    assert!(!is_uuid("0a1b2c3d-0000-4000-8000-00000000000"));
    assert!(!is_uuid("{0a1b2c3d-0000-4000-8000-000000000000}"));
    assert!(!is_uuid("0a1b2c3d-0000-4000-8000-00000000000g"));
}

#[test]
fn guid_parses_with_or_without_braces_any_case() {
    assert_eq!(
        parse_guid("{6C2B1E0A-5F3D-4A8E-9B27-3D41C8E5A9F0}"),
        Some(TUN_GUID_VALUE)
    );
    assert_eq!(
        parse_guid("6c2b1e0a-5f3d-4a8e-9b27-3d41c8e5a9f0"),
        Some(TUN_GUID_VALUE)
    );
}

#[test]
fn tun_guid_constant_parses() {
    // Every System-wide start creates the adapter from this value; `None` would fail them all.
    assert_eq!(parse_guid(TUN_GUID), Some(TUN_GUID_VALUE));
}

#[test]
fn guid_rejects_malformed_text() {
    assert_eq!(parse_guid("{6c2b1e0a-5f3d-4a8e-9b27-3d41c8e5a9f0"), None);
    assert_eq!(parse_guid("{{6c2b1e0a-5f3d-4a8e-9b27-3d41c8e5a9f0}}"), None);
    assert_eq!(parse_guid("6c2b1e0a5f3d4a8e9b273d41c8e5a9f0"), None);
    assert_eq!(parse_guid("6c2b1e0a-5f3d-4a8e-9b27-3d41c8e5a9fg"), None);
    assert_eq!(parse_guid("6c2b1e0a-5f3d-4a8e-9b27-3d41c8e5a9f0a"), None);
    assert_eq!(parse_guid(""), None);
}
