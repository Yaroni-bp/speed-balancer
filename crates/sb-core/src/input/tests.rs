use std::fs;
use std::path::{Path, PathBuf};

use super::path::{MAX_TORRENT_FILE_BYTES, check_torrent_file};
use super::*;

const HASH_HEX: &str = "0123456789abcdef0123456789abcdef01234567";

fn code(result: Result<impl std::fmt::Debug, AppError>) -> ErrorCode {
    result.unwrap_err().code
}

#[test]
fn parse_url_accepts_http_and_https() {
    let url = parse_url("  https://example.test/a.iso?x=1  ").unwrap();
    assert!(matches!(url, SourceUrl::Http(u) if u.host_str() == Some("example.test")));
    assert!(matches!(
        parse_url("http://10.0.0.1:8080/f").unwrap(),
        SourceUrl::Http(_)
    ));
}

#[test]
fn parse_url_rejects_other_schemes_and_long_links() {
    let bad = [
        "ftp://example.test/a",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "data:text/plain,x",
        "http://",
        "example.test/a.iso",
        "",
    ];
    for raw in bad {
        assert_eq!(code(parse_url(raw)), ErrorCode::InvalidUrl, "{raw:?}");
    }
    let long = format!("https://example.test/{}", "a".repeat(MAX_URL_BYTES));
    assert_eq!(code(parse_url(&long)), ErrorCode::InvalidUrl);
}

#[test]
fn parse_url_routes_magnets_to_magnet_rules() {
    let link = format!("magnet:?xt=urn:btih:{HASH_HEX}&dn=x");
    assert!(matches!(parse_url(&link).unwrap(), SourceUrl::Magnet(m) if m.info_hash == HASH_HEX));
    assert_eq!(
        code(parse_url("magnet:?dn=no-hash")),
        ErrorCode::InvalidTorrent
    );
}

#[test]
fn parse_magnet_requires_btih() {
    let upper = format!("MAGNET:?xt=URN:BTIH:{}", HASH_HEX.to_uppercase());
    assert_eq!(parse_magnet(&upper).unwrap().info_hash, HASH_HEX);
    let base32 = "magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH";
    assert_eq!(parse_magnet(base32).unwrap().info_hash, HASH_HEX);
    let bad = [
        "magnet:?dn=name",
        "magnet:?xt=urn:btmh:1220abcd",
        "magnet:?xt=urn:btih:xyz",
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef0123456g",
        "https://example.test/?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
    ];
    for raw in bad {
        assert_eq!(
            code(parse_magnet(raw)),
            ErrorCode::InvalidTorrent,
            "{raw:?}"
        );
    }
}

#[test]
fn check_mirrors_names_the_bad_link_by_index() {
    let main = Url::parse("https://a.test/f.iso").unwrap();
    let check = |links: &[&str]| {
        let links: Vec<String> = links.iter().map(|l| (*l).to_owned()).collect();
        check_mirrors(&main, &links)
    };
    let rejected = |reason: &str, index: i64| {
        AppError::invalid_input("mirrors")
            .with_param("reason", reason)
            .with_param("index", index)
    };
    let good = "http://b.test/f.iso";
    assert_eq!(check(&[good, "https://c.test/f"]).unwrap().len(), 2);
    assert!(check(&[]).unwrap().is_empty());

    let too_many = AppError::invalid_input("mirrors").with_param("reason", "too_many");
    assert_eq!(check(&[good; MAX_MIRRORS + 1]).unwrap_err(), too_many);
    // Equal to the main link or to another mirror only after parsing.
    let same_as_main = check(&[good, " HTTPS://A.test:443/f.iso"]);
    assert_eq!(same_as_main.unwrap_err(), rejected("duplicate", 1));
    let repeated = check(&["https://c.test/f", good, "http://B.test:80/f.iso"]);
    assert_eq!(repeated.unwrap_err(), rejected("duplicate", 2));
    let magnet = format!("magnet:?xt=urn:btih:{HASH_HEX}");
    for bad in ["ftp://b.test/f", "magnet:?dn=no-hash", magnet.as_str(), ""] {
        let result = check(&[good, bad]);
        assert_eq!(result.unwrap_err(), rejected("invalid_url", 1), "{bad:?}");
    }
}

#[test]
fn magnet_debug_shows_only_the_hash() {
    let link = parse_magnet(&format!(
        "magnet:?xt=urn:btih:{HASH_HEX}&tr=http://t.test/a?k=secret"
    ));
    let shown = format!("{:?}", link.unwrap());
    assert!(!shown.contains("secret") && shown.contains(HASH_HEX));
}

#[test]
fn local_abs_path_accepts_drive_paths_only() {
    for ok in [
        "C:\\Users\\me\\Downloads",
        "d:/data",
        "C:\\",
        "E:\\a b\\файли",
    ] {
        assert!(is_local_abs_path(ok), "{ok:?}");
    }
    let bad = [
        "\\\\host\\share\\x",
        "//host/share/x",
        "\\\\?\\C:\\x",
        "\\\\.\\PhysicalDrive0",
        "\\??\\C:\\x",
        "\\x",
        "C:x",
        "C:",
        "dir\\x",
        "",
        "C:\\a\\..\\b",
        "C:\\a\\.\\b",
        "C:\\x\\file:stream",
        "C:\\x\\CON",
        "C:\\x\\nul.txt",
        "C:\\a*b",
        "C:\\a\u{0}b",
    ];
    for raw in bad {
        assert!(!is_local_abs_path(raw), "{raw:?}");
    }
}

#[test]
fn save_dir_rejects_unc_device_and_relative() {
    assert!(check_save_dir("C:\\Users\\me\\Downloads").is_ok());
    for raw in ["\\\\host\\s", "\\\\?\\C:\\x", "\\\\.\\x", "C:x", "rel\\dir"] {
        let err = check_save_dir(raw).unwrap_err();
        assert_eq!(err, AppError::invalid_input("saveDir"));
    }
}

#[test]
fn torrent_path_rejects_unc_device_relative_and_extension() {
    let bad = [
        "\\\\host\\share\\a.torrent",
        "\\\\?\\C:\\a.torrent",
        "\\\\.\\C:\\a.torrent",
        "C:a.torrent",
        "a.torrent",
        "C:\\dl\\a.zip",
        "C:\\dl\\a.torrent.exe",
    ];
    for raw in bad {
        assert_eq!(
            code(check_torrent_path(Path::new(raw))),
            ErrorCode::InvalidTorrent,
            "{raw}"
        );
    }
}

/// A scratch file in the OS temp dir, removed on drop (no tempfile crate in STACK).
struct TempFile(PathBuf);

impl TempFile {
    fn with_len(name: &str, len: u64) -> Self {
        let path = std::env::temp_dir().join(format!("sb-core-{}-{name}", std::process::id()));
        fs::File::create(&path).unwrap().set_len(len).unwrap();
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn torrent_file_size_limit() {
    let ok = TempFile::with_len("ok.torrent", MAX_TORRENT_FILE_BYTES);
    assert!(check_torrent_file(&ok.0).is_ok());
    let big = TempFile::with_len("big.torrent", MAX_TORRENT_FILE_BYTES + 1);
    assert_eq!(code(check_torrent_file(&big.0)), ErrorCode::InvalidTorrent);
    assert_eq!(
        code(check_torrent_file(&std::env::temp_dir())),
        ErrorCode::InvalidTorrent
    );
    let missing = std::env::temp_dir().join("sb-core-missing.torrent");
    assert_eq!(
        code(check_torrent_file(&missing)),
        ErrorCode::InvalidTorrent
    );
}

#[test]
fn parse_incoming_keeps_valid_items_and_ignores_the_rest() {
    let args: Vec<String> = [
        "--minimized",
        "https://example.test/a.iso",
        &format!("magnet:?xt=urn:btih:{HASH_HEX}"),
        "ftp://example.test/a",
        "\\\\attacker\\share\\x.torrent",
        "\\\\?\\C:\\x.torrent",
        "C:x.torrent",
        "C:\\Program Files\\SpeedBalancer\\speedbalancer.exe",
    ]
    .map(String::from)
    .to_vec();
    let items = parse_incoming(&args);
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0],
        Incoming::Url {
            value: "https://example.test/a.iso".into()
        }
    );
    assert!(matches!(&items[1], Incoming::Magnet { value } if value.contains(HASH_HEX)));
}

#[test]
fn parse_incoming_caps_item_count() {
    let args = vec!["https://example.test/a".to_owned(); MAX_INCOMING + 5];
    assert_eq!(parse_incoming(&args).len(), MAX_INCOMING);
}
