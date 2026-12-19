//! Protocol 2 value rules: `limitBps`, `closeFlows`, `pong.channelBytes`, `setExclusions` (SEC-AC T049).

use serde_json::{Value, json};

use super::*;

fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

fn decode_app(value: &Value) -> Result<Option<AppMsg>, IpcError> {
    Decoder::<AppMsg>::new().feed(&frame(value.to_string().as_bytes()))
}

fn decode_helper(value: &Value) -> Result<Option<HelperMsg>, IpcError> {
    Decoder::<HelperMsg>::new().feed(&frame(value.to_string().as_bytes()))
}

fn spec(luid: u64, is_default: bool) -> ChannelSpec {
    ChannelSpec {
        luid,
        if_index: u32::try_from(luid).unwrap() * 10,
        weight: 1000,
        healthy: true,
        is_default,
        limit_bps: None,
        close_flows: false,
    }
}

fn with_limit(limit_bps: Option<u64>) -> [ChannelSpec; 2] {
    let mut second = spec(2, false);
    second.limit_bps = limit_bps;
    [spec(1, true), second]
}

/// A valid 64-char key derived from `n` (distinct for distinct `n`).
fn key(n: usize) -> String {
    format!("{n:064x}")
}

#[test]
fn limit_bps_bounds() {
    for bad in [0, 99_999, 10_000_000_001, u64::MAX] {
        assert_eq!(
            validate_specs(&with_limit(Some(bad))),
            Err(IpcError::InvalidChannels("limit")),
            "{bad}"
        );
    }
    for ok in [None, Some(100_000), Some(10_000_000_000)] {
        assert_eq!(validate_specs(&with_limit(ok)), Ok(()), "{ok:?}");
    }
}

#[test]
fn close_flows_requires_unhealthy() {
    let mut capped = spec(2, false);
    capped.close_flows = true;
    assert!(validate_specs(&[spec(1, true), capped]).is_err());
    capped.healthy = false;
    assert_eq!(validate_specs(&[spec(1, true), capped]), Ok(()));
}

fn update_with(channel: Value) -> Value {
    json!({"type": "update", "id": 9, "channels": [channel]})
}

#[test]
fn close_flows_is_required_and_limit_defaults_to_null() {
    let base = json!({"luid": 1, "ifIndex": 2, "weight": 1, "healthy": true, "isDefault": true});
    let mut no_close = base.clone();
    no_close["limitBps"] = json!(null);
    assert_eq!(decode_app(&update_with(no_close)), Err(IpcError::Schema));
    let mut no_limit = base;
    no_limit["closeFlows"] = json!(false);
    let Some(AppMsg::Update { channels, .. }) = decode_app(&update_with(no_limit)).unwrap() else {
        panic!("update expected");
    };
    assert_eq!(channels[0].limit_bps, None);
}

fn pong(entries: &[(u64, u64)]) -> Value {
    let bytes: Vec<Value> = entries
        .iter()
        .map(|(luid, rx)| json!({"luid": luid, "rx": rx, "tx": 1}))
        .collect();
    json!({"type": "pong", "re": 1, "state": "active", "flows": 0, "channelBytes": bytes})
}

#[test]
fn pong_channel_bytes_rules() {
    let sixteen: Vec<(u64, u64)> = (1..=16).map(|i| (i, i * 10)).collect();
    assert!(decode_helper(&pong(&sixteen)).unwrap().is_some());
    assert!(decode_helper(&pong(&[])).unwrap().is_some());
    let seventeen: Vec<(u64, u64)> = (1..=17).map(|i| (i, 0)).collect();
    assert_eq!(
        decode_helper(&pong(&seventeen)),
        Err(IpcError::ChannelBytes("count"))
    );
    assert_eq!(
        decode_helper(&pong(&[(5, 1), (5, 2)])),
        Err(IpcError::ChannelBytes("duplicate luid"))
    );
    let mut extra = pong(&[(1, 1)]);
    extra["channelBytes"][0]["x"] = json!(0);
    assert_eq!(decode_helper(&extra), Err(IpcError::Schema));
    let mut missing = pong(&[]);
    missing.as_object_mut().unwrap().remove("channelBytes");
    assert_eq!(decode_helper(&missing), Err(IpcError::Schema));
}

#[test]
fn hello_ok_of_another_protocol_decodes_for_the_handshake_to_refuse() {
    let old = json!({"type": "helloOk", "re": 1, "protocol": 1, "helperVersion": "0.1.0", "recovered": false});
    let Some(HelperMsg::HelloOk { protocol, .. }) = decode_helper(&old).unwrap() else {
        panic!("helloOk expected");
    };
    assert_ne!(protocol, PROTOCOL);
}

#[test]
fn exclusion_keys_accept_a_full_valid_set() {
    let keys: Vec<String> = (0..MAX_EXCLUSIONS).map(key).collect();
    let checked = validate_exclusion_keys(&keys).unwrap();
    assert_eq!(checked.len(), MAX_EXCLUSIONS);
    assert_eq!(checked[3].as_str(), keys[3]);
    assert_eq!(validate_exclusion_keys(&[]), Ok(Vec::new()));
}

#[test]
fn exclusion_keys_reject_count_and_duplicates() {
    let too_many: Vec<String> = (0..=MAX_EXCLUSIONS).map(key).collect();
    assert_eq!(
        validate_exclusion_keys(&too_many),
        Err(IpcError::InvalidExclusions("count"))
    );
    assert_eq!(
        validate_exclusion_keys(&[key(1), key(2), key(1)]),
        Err(IpcError::InvalidExclusions("duplicate key"))
    );
}

/// Every bad form, most of them exactly 64 bytes so the alphabet check (not the length) decides.
#[test]
fn exclusion_keys_reject_every_bad_form() {
    let hex63 = "a".repeat(63);
    let bad = [
        "é".repeat(64),
        format!("{}é", "b".repeat(62)),
        format!("{}０", "c".repeat(61)),
        format!("{hex63} "),
        format!("{hex63}\0"),
        format!("{hex63}A"),
        "A".repeat(64),
        format!("{hex63}g"),
        hex63.clone(),
        "a".repeat(65),
        String::new(),
    ];
    for text in bad {
        assert_eq!(
            validate_exclusion_keys(&[key(1), text.clone()]),
            Err(IpcError::InvalidExclusions("key form")),
            "{text:?}"
        );
    }
}

fn set_exclusions(keys: Vec<String>) -> AppMsg {
    AppMsg::SetExclusions { id: 3, keys }
}

#[test]
fn two_hundred_keys_fit_one_frame_and_more_do_not() {
    let full = encode(&set_exclusions((0..MAX_EXCLUSIONS).map(key).collect())).unwrap();
    assert!(full.len() <= MAX_FRAME + 4);
    let decoded = Decoder::<AppMsg>::new().feed(&full).unwrap();
    let Some(AppMsg::SetExclusions { keys, .. }) = decoded else {
        panic!("setExclusions expected");
    };
    assert_eq!(keys.len(), MAX_EXCLUSIONS);
    let huge = set_exclusions((0..1000).map(key).collect());
    assert!(matches!(encode(&huge), Err(IpcError::FrameLength(_))));
}

#[test]
fn set_exclusions_rejects_unknown_fields() {
    let extra = json!({"type": "setExclusions", "id": 1, "keys": [], "paths": []});
    assert_eq!(decode_app(&extra), Err(IpcError::Schema));
    let missing = json!({"type": "setExclusions", "id": 1});
    assert_eq!(decode_app(&missing), Err(IpcError::Schema));
}

#[test]
fn exclusion_key_debug_hides_the_key() {
    let keys = validate_exclusion_keys(&[key(42)]).unwrap();
    assert!(!format!("{keys:?}").contains(&key(42)));
}
