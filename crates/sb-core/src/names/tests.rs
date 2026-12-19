use std::path::Path;

use url::Url;

use super::*;
use crate::api::ErrorCode;

/// The invariants SECURITY.md T004 requires of every sanitized name.
fn assert_safe(name: &str) {
    assert!(!name.is_empty());
    assert!(!name.contains(['\\', '/', ':']), "{name:?} has a separator");
    assert!(
        !name.chars().any(char::is_control),
        "{name:?} has a control char"
    );
    assert!(name != "." && name != "..");
    assert!(
        !name.ends_with(['.', ' ']),
        "{name:?} has a trailing dot/space"
    );
    assert!(!is_reserved(name), "{name:?} is reserved");
    assert!(utf16_len(name) <= MAX_NAME_UTF16, "{name:?} is too long");
}

#[test]
fn sanitize_hostile_inputs_yield_one_safe_component() {
    let cases = [
        "../x",
        "..\\x",
        "../a",
        "C:\\x",
        "C:x",
        "a:b",
        "x::$DATA",
        "con.txt",
        "nul ",
        "a.",
        "\\\\srv\\s",
        "a<b>.zip",
        "com1.txt",
        "COM¹.log",
        "lpt9",
        "CON .txt",
        "conin$",
        "..",
        ".",
        "",
        "   ",
        "a\u{0}b\u{1f}c\u{7f}",
        "x\u{202e}gpj.exe",
        "dir/",
        "a|b?c*d\"e",
    ];
    for raw in cases {
        assert_safe(&sanitize(raw));
    }
}

#[test]
fn sanitize_expected_results() {
    let cases = [
        ("../x", "x"),
        ("..\\x", "x"),
        ("C:\\x", "x"),
        ("C:x", "C_x"),
        ("a:b", "a_b"),
        ("x::$DATA", "x__$DATA"),
        ("con.txt", "_con.txt"),
        ("com1.txt", "_com1.txt"),
        ("COM²", "_COM²"),
        ("nul ", "_nul"),
        ("a.", "a"),
        ("file . . ", "file"),
        ("\\\\srv\\s", "s"),
        ("a<b>.zip", "a_b_.zip"),
        ("..", FALLBACK_NAME),
        ("", FALLBACK_NAME),
        ("console.txt", "console.txt"),
        ("com10.txt", "com10.txt"),
        ("report.pdf", "report.pdf"),
    ];
    for (raw, expected) in cases {
        assert_eq!(sanitize(raw), expected, "{raw:?}");
    }
}

#[test]
fn sanitize_caps_length_and_keeps_extension() {
    let long = format!("{}.zip", "a".repeat(300));
    let short = sanitize(&long);
    assert_eq!(utf16_len(&short), MAX_NAME_UTF16);
    assert!(short.ends_with(".zip"));
    // Astral chars take 2 UTF-16 units; the cut must not split one.
    let wide = sanitize(&"😀".repeat(150));
    assert_eq!(utf16_len(&wide), MAX_NAME_UTF16);
    assert_safe(&sanitize(&format!("{}. .", "b".repeat(299))));
}

#[test]
fn sanitize_never_decodes() {
    assert_eq!(sanitize("%2e%2e%2f"), "%2e%2e%2f");
}

#[test]
fn rfc5987_value_is_decoded_once_then_sanitized() {
    let traversal = decode_ext_value("UTF-8''%2e%2e%2f").unwrap();
    assert_eq!(traversal, "../");
    assert_eq!(sanitize(&traversal), FALLBACK_NAME);
    assert_eq!(decode_ext_value("UTF-8''%252e").unwrap(), "%2e");
    assert_eq!(
        decode_ext_value("utf-8'uk'%D1%84%D0%B0%D0%B9%D0%BB.txt").unwrap(),
        "файл.txt"
    );
    assert_eq!(decode_ext_value("iso-8859-1''caf%E9").unwrap(), "café");
    assert_eq!(decode_ext_value("koi8-r''x"), None);
    assert_eq!(decode_ext_value("no-quotes"), None);
}

#[test]
fn content_disposition_prefers_extended_name_and_sanitizes() {
    let header = "attachment; filename=\"plain.txt\"; filename*=UTF-8''..%2F..%2Fevil.exe";
    assert_eq!(from_content_disposition(header).unwrap(), "evil.exe");
    let quoted = "attachment; filename=\"a;b\\\"c.zip\"";
    assert_eq!(from_content_disposition(quoted).unwrap(), "a;b_c.zip");
    assert_eq!(
        from_content_disposition("attachment; filename=CON"),
        Some("_CON".into())
    );
    assert_eq!(from_content_disposition("inline"), None);
}

#[test]
fn url_path_name_is_decoded_once() {
    let url = Url::parse("https://example.test/files/a%252e%2Fb.iso?x=1").unwrap();
    assert_eq!(from_url_path(&url).unwrap(), "b.iso");
    let trailing = Url::parse("https://example.test/dir/name.zip/").unwrap();
    assert_eq!(from_url_path(&trailing).unwrap(), "name.zip");
}

#[test]
fn join_name_parent_is_always_the_save_dir() {
    let dir = Path::new("/srv/downloads");
    for raw in [
        "../../etc/passwd",
        "..\\..\\x",
        "C:\\Windows\\x",
        "\\\\srv\\s\\x",
        "..",
        "",
    ] {
        let joined = join_name(dir, raw);
        assert_eq!(joined.parent(), Some(dir), "{raw:?} escaped: {joined:?}");
    }
}

#[test]
fn unique_name_adds_numbered_suffix_case_insensitively() {
    let mut listing = vec!["file.zip".to_owned()];
    assert_eq!(unique_name(&listing, "file.zip"), "file (1).zip");
    listing.push("FILE (1).ZIP".to_owned());
    assert_eq!(unique_name(&listing, "file.zip"), "file (2).zip");
    assert_eq!(unique_name(&listing, "other.zip"), "other.zip");
    assert_eq!(unique_name(["README"], "readme"), "readme (1)");
    let long = format!("{}.zip", "a".repeat(196));
    let numbered = unique_name([long.as_str()], &long);
    assert!(utf16_len(&numbered) <= MAX_NAME_UTF16);
    assert!(numbered.ends_with(" (1).zip"));
}

#[test]
fn unique_name_with_a_huge_extension_survives_sanitize() {
    for ext_len in [190, 197, 199, 250] {
        let name = sanitize(&format!("a.{}", "x".repeat(ext_len)));
        let numbered = unique_name([name.as_str()], &name);
        assert_eq!(sanitize(&numbered), numbered, "ext {ext_len}");
        assert_ne!(numbered.to_lowercase(), name.to_lowercase());
        assert!(numbered.starts_with("a (1)."), "{numbered}");
    }
}

#[test]
fn check_relative_path_accepts_plain_paths() {
    let path = check_relative_path("Album/CD 1/01 track.flac").unwrap();
    assert_eq!(path, Path::new("Album").join("CD 1").join("01 track.flac"));
}

#[test]
fn check_relative_path_rejects_escapes_and_reserved() {
    let bad = [
        "",
        "..",
        "../x",
        "a/../../x",
        "a/./b",
        "/abs",
        "\\abs",
        "C:\\x",
        "C:x",
        "x:ads",
        "con",
        "dir/aux.txt",
        "a//b",
        "a/",
        "dir./x",
        "x ",
        "a\u{0}b",
        "\\\\srv\\s",
    ];
    for rel in bad {
        let err = check_relative_path(rel).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidTorrent, "{rel:?}");
    }
}
