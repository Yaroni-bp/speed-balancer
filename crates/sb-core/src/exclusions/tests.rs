//! D31 key + `validate_path` + list rules (T055 AC, SEC-AC R45). Key vectors were computed outside this code:
//! `printf 'sb-exclusion-v1\0%s' '<normal form>' | sha256sum`.

use super::*;
use crate::api::{ErrorCode, ParamValue};

const SELF_EXE: &str = r"C:\Program Files\Speed Balancer\speedbalancer.exe";

fn reason(path: &str) -> Option<ExclusionRejectReason> {
    validate_path(path, SELF_EXE).err()
}

fn key_of(path: &str) -> ExclusionKey {
    key(path).expect("keyed path")
}

#[test]
fn rejects_non_local_forms() {
    let cases = [
        r"\\srv\x.exe",
        r"\\?\C:\x.exe",
        r"C:x.exe",
        r"x.exe",
        r"//srv/share/x.exe",
        r"\??\C:\x.exe",
        r"\\.\C:\x.exe",
        r"\\?\UNC\srv\x.exe",
        r"C:\a\b:x.exe",
        "C:\\a\\b\0.exe",
        "C:\\a\\b\u{7}.exe",
        r"C:\a\..\b.exe",
        r"C:\a\.\b.exe",
        r"\x.exe",
        "",
    ];
    for path in cases {
        assert_eq!(
            reason(path),
            Some(ExclusionRejectReason::NotLocal),
            "{path:?}"
        );
    }
}

/// SEC-T055 L1: Win32 strips a trailing `.`/space, so these alias another path (own exe included).
#[test]
fn rejects_components_ending_in_dot_or_space() {
    let cases = [
        r"C:\Program Files.\Speed Balancer\speedbalancer.exe",
        r"C:\a.\b.exe",
        r"C:\a \b.exe",
        r"C:\a\b..\x.exe",
        r"C:\a\b.exe.",
        r"C:\a\b.exe ",
        r"C:/a /b.exe",
    ];
    for path in cases {
        assert_eq!(
            reason(path),
            Some(ExclusionRejectReason::NotLocal),
            "{path:?}"
        );
    }
    assert_eq!(reason(r"C:\a\.cfg\b.exe"), None, "a leading dot is fine");
    assert_eq!(reason(r"C:\My Games\b.exe"), None, "an inner space is fine");
}

#[test]
fn rejects_non_exe_and_too_long() {
    assert_eq!(
        reason(r"C:\a\b.EXE.lnk"),
        Some(ExclusionRejectReason::NotExe)
    );
    assert_eq!(reason(r"C:\a\b.txt"), Some(ExclusionRejectReason::NotExe));
    assert_eq!(reason(r"C:\a\"), Some(ExclusionRejectReason::NotExe));
    let long = format!(r"C:\{}.exe", "a".repeat(MAX_PATH_UNITS + 1 - 7));
    assert_eq!(long.encode_utf16().count(), MAX_PATH_UNITS + 1);
    assert_eq!(reason(&long), Some(ExclusionRejectReason::TooLong));
    assert_eq!(key(&long), None);
    let max = format!(r"C:\{}.exe", "a".repeat(MAX_PATH_UNITS - 7));
    assert_eq!(reason(&max), None);
}

#[test]
fn rejects_the_running_exe_in_any_case() {
    for path in [
        SELF_EXE,
        r"c:/program files/speed balancer/SPEEDBALANCER.EXE",
    ] {
        assert_eq!(reason(path), Some(ExclusionRejectReason::OwnExe));
    }
    assert_eq!(reason(r"C:\Games\game.exe"), None);
    assert_eq!(reason(r"C:\Games\GAME.Exe"), None);
}

#[test]
fn rejection_error_has_field_and_reason_only() {
    let err = reject_error(ExclusionRejectReason::NotLocal);
    assert_eq!(err.code, ErrorCode::InvalidInput);
    let params = err.params.expect("params");
    assert_eq!(params.len(), 2);
    assert_eq!(params.get("field"), Some(&ParamValue::from("path")));
    assert_eq!(params.get("reason"), Some(&ParamValue::from("not_local")));
}

#[test]
fn case_and_separators_give_one_key() {
    assert_eq!(key_of(r"\\?\C:\A\B.EXE"), key_of("c:/a/b.exe"));
    assert_eq!(key_of(r"C:\a\\b.exe"), key_of(r"C:\A\B.EXE"));
    assert_ne!(key_of(r"C:\a\b.exe"), key_of(r"D:\a\b.exe"));
    assert_eq!(normalize("c:/a//b.exe").as_deref(), Some(r"C:\A\B.EXE"));
    assert_eq!(
        normalize("d:/straße/été.exe").as_deref(),
        Some(r"D:\STRAßE\ÉTÉ.EXE")
    );
}

#[test]
fn normalize_rejects_what_d31_rejects() {
    for path in [
        r"\\srv\x.exe",
        r"\\.\C:\x.exe",
        r"\??\C:\x.exe",
        r"\\?\UNC\s\x.exe",
        r"C:x.exe",
    ] {
        assert_eq!(normalize(path), None, "{path:?}");
    }
    assert_eq!(normalize(r"C:\a\..\b.exe"), None);
    assert_eq!(normalize("Cé"), None);
}

#[test]
fn known_key_vectors() {
    let vectors = [
        (
            r"C:\A\B.EXE",
            "e6867fd2f19ce7dd032fbab8cb5d1ab0469cb4215c70cafd4377c9062a1524fc",
        ),
        (
            r"C:\Program Files\Example Launcher\launcher.exe",
            "eef4f5d948b9511b791e5802cf87a511e86cf6af399d181f6b8ba04673ee4766",
        ),
        (
            "d:/spiele/été/straße.exe",
            "29b2dfea3f855cf4875ffbddf77fe57d4f18f48876c6eaaed2d79753abc3708c",
        ),
    ];
    for (path, expected) in vectors {
        assert_eq!(key_of(path).as_str(), expected, "{path:?}");
    }
}

#[test]
fn admit_rejects_duplicate_then_limit() {
    let listed: Vec<ExclusionKey> = (0..MAX_EXCLUSIONS)
        .map(|i| key_of(&format!(r"C:\apps\a{i}.exe")))
        .collect();
    let new = key_of(r"C:\apps\new.exe");
    assert_eq!(admit(&listed[..MAX_EXCLUSIONS - 1], &new), Ok(()));
    assert_eq!(admit(&listed, &new), Err(ExclusionRejectReason::Limit));
    let same = key_of(r"c:/APPS/A0.EXE");
    assert_eq!(admit(&listed, &same), Err(ExclusionRejectReason::Duplicate));
}

#[test]
fn file_name_is_the_last_component() {
    assert_eq!(file_name(r"C:\Games\x\game.exe"), "game.exe");
    assert_eq!(file_name("C:/a/b.exe"), "b.exe");
}

#[test]
fn icon_url_is_bounded() {
    let mut png = PNG_HEAD.to_vec();
    let url = icon_data_url(&png).expect("32 px icon");
    assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));
    png[19] = 33;
    assert_eq!(icon_data_url(&png), None);
    png[19] = 32;
    png.resize(13 * 1024, 0);
    assert_eq!(icon_data_url(&png), None);
    assert_eq!(icon_data_url(b"GIF89a"), None);
}

/// PNG signature + IHDR header of a 32 × 32 image.
const PNG_HEAD: [u8; 24] = [
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
    0, 32, 0, 0, 0, 32,
];
