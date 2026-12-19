use std::io::Cursor;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::origins::Allowed;
use super::peer::{APP_EXE, peer_matches, sibling_image};
use super::*;
use crate::ipc::{Decoder, IpcError, encode};

const FIXTURE: &str = include_str!("../../../../contracts/fixtures/nm-handoff.json");
const PIPE_FIXTURE: &str = include_str!("../../../../contracts/fixtures/pipe-handoff.json");
const OUR_ID: &str = "hdoembpopenhadgnbdnnfjgecmmhgako";
const OUR_ORIGIN: &str = "chrome-extension://hdoembpopenhadgnbdnnfjgecmmhgako/";
const OUR_GECKO: &str = "speedbalancer@hdoembpopenhadgnbdnnfjgecmmhgako";

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn with(field: &str, value: Value) -> Value {
    let mut msg = fixture();
    msg[field] = value;
    msg
}

/// The whole host path for one body: schema, then field rules.
fn check(msg: &Value) -> Result<Validated, Refuse> {
    let body = serde_json::to_vec(msg).unwrap();
    validate(&parse_request(&body)?)
}

fn invalid(msg: &Value) -> bool {
    check(msg) == Err(Refuse)
}

fn argv(args: &[&str]) -> Vec<String> {
    std::iter::once("sb-nmhost.exe")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}

fn allowed_from_argv(args: &[&str]) -> bool {
    origin_from_argv(&argv(args)).is_some_and(origins::is_allowed)
}

// --- origins ---

#[test]
fn chrome_form_takes_argv1_exactly() {
    assert!(allowed_from_argv(&[OUR_ORIGIN, "--parent-window=0"]));
    assert!(allowed_from_argv(&[OUR_ORIGIN]));
    let variants = [
        "chrome-extension://hdoembpopenhadgnbdnnfjgecmmhgako",
        "chrome-extension://hdoembpopenhadgnbdnnfjgecmmhgako//",
        "CHROME-EXTENSION://hdoembpopenhadgnbdnnfjgecmmhgako/",
        "chrome-extension://hdoembpopenhadgnbdnnfjgecmmhgakp/",
        " chrome-extension://hdoembpopenhadgnbdnnfjgecmmhgako/",
        "chrome-extension:///",
        "",
    ];
    for origin in variants {
        assert!(
            !allowed_from_argv(&[origin, "--parent-window=0"]),
            "{origin:?}"
        );
    }
    assert!(!allowed_from_argv(&[]));
}

#[test]
fn firefox_form_takes_argv2_exactly() {
    assert!(allowed_from_argv(&["C:\\x\\host.json", OUR_GECKO]));
    assert!(!allowed_from_argv(&["C:\\x\\host.json", "other@ext"]));
    assert!(!allowed_from_argv(&["C:\\x\\host.json", ""]));
    assert!(!allowed_from_argv(&["C:\\x\\host.json"]));
}

#[test]
fn no_cross_form_match() {
    // Chromium origin in the gecko slot, gecko ID in the origin slot.
    assert!(!allowed_from_argv(&["C:\\x\\host.json", OUR_ORIGIN]));
    assert!(!allowed_from_argv(&[OUR_GECKO]));
    assert!(!allowed_from_argv(&[OUR_GECKO, "--parent-window=0"]));
    // A Chrome-form argv[1] that is wrong never falls back to argv[2].
    assert!(!allowed_from_argv(&[
        "chrome-extension://other/",
        OUR_GECKO
    ]));
}

#[test]
fn null_or_malformed_chromium_id_allows_nothing() {
    for id in [
        json!(null),
        json!(""),
        json!("short"),
        json!(OUR_ID.to_uppercase()),
    ] {
        let allowed = Allowed::from_json(&json!({ "chromiumId": id, "geckoId": null }).to_string());
        assert!(!allowed.contains("chrome-extension:///"), "{id}");
        assert!(!allowed.contains("chrome-extension://"), "{id}");
        assert!(!allowed.contains(""), "{id}");
    }
    assert_eq!(Allowed::from_json("not json"), Allowed::default());
    let ours = Allowed::from_json(&json!({ "chromiumId": OUR_ID, "version": 1 }).to_string());
    assert!(ours.contains(OUR_ORIGIN));
}

// --- frame ---

fn framed(len: u32, body: &[u8]) -> Cursor<Vec<u8>> {
    let mut bytes = len.to_ne_bytes().to_vec();
    bytes.extend_from_slice(body);
    Cursor::new(bytes)
}

#[test]
fn bad_length_refused_without_reading_body() {
    for len in [0u32, 65_537, u32::MAX] {
        let mut input = framed(len, b"{\"v\":1,\"type\":\"ping\"}");
        assert!(matches!(read_frame(&mut input), Err(FrameError::Length(l)) if l == len));
        assert_eq!(input.position(), 4, "body must stay unread for {len}");
    }
}

#[test]
fn frame_reads_exactly_its_length() {
    let body = br#"{"v":1,"type":"ping"}"#;
    let mut input = framed(body.len() as u32, &[body.as_slice(), b"trailing"].concat());
    assert_eq!(read_frame(&mut input).unwrap(), body);
    assert!(matches!(
        read_frame(&mut framed(10, b"short")),
        Err(FrameError::Io(_))
    ));
    let max = vec![b' '; 65_536];
    assert_eq!(read_frame(&mut framed(65_536, &max)).unwrap().len(), 65_536);
}

#[test]
fn reply_frame_is_native_endian_and_small() {
    let mut out = Vec::new();
    write_frame(&mut out, &Refuse.reply()).unwrap();
    let len = u32::from_ne_bytes(out[..4].try_into().unwrap()) as usize;
    assert_eq!(len, out.len() - 4);
    assert!(len < 1024);
    let reply: Value = serde_json::from_slice(&out[4..]).unwrap();
    assert_eq!(
        reply,
        json!({ "v": 1, "type": "refused", "id": null, "reason": "invalid" })
    );
}

// --- schema ---

#[test]
fn fixture_and_ping_pass() {
    assert!(matches!(check(&fixture()), Ok(Validated::Handoff(_))));
    assert_eq!(
        check(&json!({ "v": 1, "type": "ping" })),
        Ok(Validated::Ping)
    );
}

#[test]
fn schema_rejects_unknown_fields_versions_and_types() {
    let cases = [
        with("extra", json!(1)),
        with("v", json!(2)),
        with("type", json!("cancel")),
        json!({ "v": 1, "type": "ping", "extra": 1 }),
        json!({ "v": 2, "type": "ping" }),
        json!({ "type": "ping" }),
        json!({ "v": 1 }),
    ];
    for msg in &cases {
        assert!(invalid(msg), "{msg}");
    }
    assert_eq!(parse_request(b"\xff\xfe"), Err(Refuse));
}

// --- fields ---

#[test]
fn id_must_be_uuid_v4() {
    for id in [
        "3f2a1b0c-9d8e-3f7a-8b6c-5d4e3f2a1b0c",
        "3f2a1b0c-9d8e-4f7a-cb6c-5d4e3f2a1b0c",
        "3F2A1B0C-9D8E-4F7A-8B6C-5D4E3F2A1B0C",
        "3f2a1b0c9d8e4f7a8b6c5d4e3f2a1b0c",
        "3f2a1b0c-9d8e-4f7a-8b6c-5d4e3f2a1b0",
        "",
    ] {
        assert!(invalid(&with("id", json!(id))), "{id}");
    }
}

#[test]
fn url_follows_input_rules() {
    let long = format!("https://example.org/{}", "a".repeat(8192));
    for url in [
        "ftp://example.org/a",
        "file:///C:/x",
        "javascript:alert(1)",
        "https://",
        long.as_str(),
        "https://example.org/a\r\nX-Injected: 1",
        "https://example.org/a\tb",
        " https://example.org/a",
    ] {
        assert!(invalid(&with("url", json!(url))), "{url:?}");
    }
    let magnet = json!("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
    let mut msg = with("url", magnet);
    msg["cookies"] = json!(null);
    assert!(check(&msg).is_ok());
}

#[test]
fn file_name_rejects_long_control_and_bidi() {
    assert!(check(&with("fileName", json!("ü".repeat(1024)))).is_ok());
    assert!(invalid(&with("fileName", json!("a".repeat(1025)))));
    for bad in [
        '\0', '\n', '\u{7f}', '\u{9b}', '\u{061C}', '\u{200E}', '\u{200F}',
    ] {
        assert!(
            invalid(&with("fileName", json!(format!("a{bad}b")))),
            "{bad:?}"
        );
    }
    for c in ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}') {
        assert!(
            invalid(&with("fileName", json!(format!("report{c}fdp.exe")))),
            "{c:?}"
        );
    }
}

#[test]
fn size_bytes_at_most_2_pow_53() {
    assert!(check(&with("sizeBytes", json!(1u64 << 53))).is_ok());
    assert!(invalid(&with("sizeBytes", json!((1u64 << 53) + 1))));
    assert!(invalid(&with("sizeBytes", json!(-1))));
    assert!(invalid(&with("sizeBytes", json!(1.5))));
}

#[test]
fn referrer_http_only_without_userinfo() {
    for bad in [
        "ftp://example.org/",
        "javascript:alert(1)",
        "https://user@example.org/",
        "https://user:pass@example.org/",
        "https://:pass@example.org/",
        "https://@example.org/",
        "https://example.org/\r\nX-Injected: 1",
        "not a url",
    ] {
        assert!(invalid(&with("referrer", json!(bad))), "{bad:?}");
    }
    let long = format!("https://example.org/{}", "a".repeat(8192));
    assert!(invalid(&with("referrer", json!(long))));
    assert!(check(&with("referrer", json!("http://example.org/p?q=a@b"))).is_ok());
    assert!(check(&with("referrer", json!(null))).is_ok());
}

#[test]
fn user_agent_printable_ascii_up_to_512() {
    assert!(check(&with("userAgent", json!("a".repeat(512)))).is_ok());
    assert!(invalid(&with("userAgent", json!("a".repeat(513)))));
    for bad in ["a\tb", "a\r\nb", "a\u{7f}", "Mozilla ü"] {
        assert!(invalid(&with("userAgent", json!(bad))), "{bad:?}");
    }
}

#[test]
fn cookies_limits_and_http_only() {
    assert!(check(&with("cookies", json!("a=1;\tb=2"))).is_ok());
    assert!(check(&with("cookies", json!("a".repeat(32_768)))).is_ok());
    assert!(invalid(&with("cookies", json!("a".repeat(32_769)))));
    for bad in ["a=1\r\nX: y", "a=1\nb", "a=\u{0}"] {
        assert!(invalid(&with("cookies", json!(bad))), "{bad:?}");
    }
    let magnet = json!("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
    let mut msg = with("url", magnet);
    msg["cookies"] = json!("a=1");
    assert!(invalid(&msg));
}

#[test]
fn refused_reply_never_echoes_input() {
    let msg = with("cookies", json!("secret-sentinel\r\n"));
    let refuse = check(&msg).unwrap_err();
    let reply = serde_json::to_string(&refuse.reply()).unwrap();
    assert!(!reply.contains("secret-sentinel"));
    assert!(!reply.contains("3f2a1b0c"), "not even the id: {reply}");
}

// --- pipe leg ---

#[test]
fn pipe_message_is_the_validated_fields_without_v() {
    let Ok(validated) = check(&fixture()) else {
        panic!("fixture must pass");
    };
    let sent = serde_json::to_value(validated.into_pipe_msg()).unwrap();
    assert_eq!(sent, serde_json::from_str::<Value>(PIPE_FIXTURE).unwrap());
}

#[test]
fn app_decoder_revalidates_host_messages() {
    let mut bad: Value = serde_json::from_str(PIPE_FIXTURE).unwrap();
    bad["cookies"] = json!("a=1\r\nX: y");
    let frame = encode(&bad).unwrap();
    let mut decoder = Decoder::<HostMsg>::new();
    assert_eq!(decoder.feed(&frame).unwrap_err(), IpcError::Schema);
    let good: Value = serde_json::from_str(PIPE_FIXTURE).unwrap();
    let mut decoder = Decoder::<HostMsg>::new();
    assert!(decoder.feed(&encode(&good).unwrap()).unwrap().is_some());
}

// --- redaction ---

#[test]
fn debug_output_hides_url_cookies_referrer_and_agent() {
    let mut msg = fixture();
    msg["url"] = json!("https://sentinel-host.example/sentinel-path");
    msg["referrer"] = json!("https://sentinel-ref.example/");
    msg["userAgent"] = json!("SentinelAgent/1.0");
    msg["cookies"] = json!("sentinel_cookie=1");
    let ext = parse_request(&serde_json::to_vec(&msg).unwrap()).unwrap();
    let validated = validate(&ext).unwrap();
    let printed = [
        format!("{ext:?}"),
        format!("{validated:?}"),
        format!("{:?}", validated.clone().into_pipe_msg()),
    ];
    for text in printed {
        assert!(!text.to_lowercase().contains("sentinel"), "{text}");
        assert!(text.contains("3f2a1b0c"), "id stays visible: {text}");
    }
}

// --- rate window ---

#[test]
fn rate_window_admits_10_per_60s() {
    let mut rate = RateWindow::new(10, Duration::from_secs(60));
    let t0 = Instant::now();
    for i in 0..10 {
        assert!(rate.admit(t0 + Duration::from_secs(i)), "#{i}");
    }
    assert!(
        !rate.admit(t0 + Duration::from_secs(30)),
        "11th within 60 s"
    );
    assert!(!rate.admit(t0 + Duration::from_millis(59_999)));
    assert!(
        rate.admit(t0 + Duration::from_secs(60)),
        "first one expired"
    );
    assert!(!rate.admit(t0 + Duration::from_secs(60)));
}

// --- pipe peer ---

const OWN: &str = r"C:\Program Files\Speed Balancer\sb-nmhost.exe";
const APP: &str = r"C:\Program Files\Speed Balancer\speedbalancer.exe";
const SID: &str = "S-1-5-21-1-2-3-1001";

#[test]
fn peer_must_be_sibling_image_and_same_user() {
    let expected = sibling_image(OWN, APP_EXE).unwrap();
    assert_eq!(expected, APP);
    assert!(peer_matches(&expected, SID, APP, SID));
    assert!(peer_matches(&expected, SID, &APP.to_uppercase(), SID));
    let wrong_images = [
        r"C:\Program Files\Speed Balancer\evilspeedbalancer.exe",
        r"C:\Users\x\Speed Balancer\speedbalancer.exe",
        r"C:\Program Files\Speed Balancer\speedbalancer.exe.bak",
        r"\\?\C:\Program Files\Speed Balancer\speedbalancer.exe",
        r"C:\PROGRA~1\Speed Balancer\speedbalancer.exe",
        // Full Unicode case mapping would equate these; NTFS does not.
        "C:\\Program \u{FB01}les\\Speed Balancer\\speedbalancer.exe",
        "C:\\Program Files\\Speed Balancer\\\u{17F}peedbalancer.exe",
        "",
    ];
    for image in wrong_images {
        assert!(!peer_matches(&expected, SID, image, SID), "{image}");
    }
    assert!(!peer_matches(&expected, SID, APP, "S-1-5-21-1-2-3-1002"));
    assert!(!peer_matches(&expected, "", APP, ""));
    assert_eq!(sibling_image("sb-nmhost.exe", APP_EXE), None);
}
