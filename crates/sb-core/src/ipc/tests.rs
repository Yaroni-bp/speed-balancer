use serde_json::{Value, json};

use super::*;
use crate::api::Balancing;

fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

fn decode_app(bytes: &[u8]) -> Result<Option<AppMsg>, IpcError> {
    Decoder::<AppMsg>::new().feed(bytes)
}

fn decode_json(value: &Value) -> Result<Option<AppMsg>, IpcError> {
    decode_app(&frame(value.to_string().as_bytes()))
}

fn spec(luid: u64, if_index: u32, is_default: bool) -> ChannelSpec {
    ChannelSpec {
        luid,
        if_index,
        weight: 100,
        healthy: true,
        is_default,
        limit_bps: None,
        close_flows: false,
    }
}

#[test]
fn frame_length_zero_and_over_limit_are_rejected() {
    assert_eq!(
        decode_app(&0u32.to_le_bytes()),
        Err(IpcError::FrameLength(0))
    );
    let too_big = u32::try_from(MAX_FRAME + 1).unwrap();
    assert_eq!(
        decode_app(&too_big.to_le_bytes()),
        Err(IpcError::FrameLength(too_big))
    );
    assert_eq!(
        decode_app(&u32::MAX.to_le_bytes()),
        Err(IpcError::FrameLength(u32::MAX))
    );
}

#[test]
fn invalid_utf8_unknown_type_and_extra_fields_are_rejected() {
    assert_eq!(
        decode_app(&frame(b"{\"type\":\"ping\",\"id\":\xff}")),
        Err(IpcError::Utf8)
    );
    assert_eq!(
        decode_json(&json!({"type": "reboot", "id": 1})),
        Err(IpcError::Schema)
    );
    assert_eq!(
        decode_json(&json!({"type": "ping", "id": 1, "x": 0})),
        Err(IpcError::Schema)
    );
    assert_eq!(decode_json(&json!({"id": 1})), Err(IpcError::Schema));
    let extra_in_spec = json!({"type": "update", "id": 3, "channels": [
        {"luid": 1, "ifIndex": 2, "weight": 1, "healthy": true, "isDefault": true,
         "limitBps": null, "closeFlows": false, "x": 1}
    ]});
    assert_eq!(decode_json(&extra_in_spec), Err(IpcError::Schema));
}

#[test]
fn valid_messages_decode_and_wrong_protocol_is_rejected() {
    let ping = decode_json(&json!({"type": "ping", "id": 1})).unwrap();
    assert_eq!(ping, Some(AppMsg::Ping { id: 1 }));
    let token = "ab".repeat(32);
    let hello = json!({"type": "hello", "id": 1, "protocol": 2, "token": token});
    let Some(AppMsg::Hello { token: got, .. }) = decode_json(&hello).unwrap() else {
        panic!("hello expected");
    };
    assert!(got.ct_eq(&token) && !got.ct_eq(&"ab".repeat(31)));
    for protocol in [0, 1, 3] {
        let other = json!({"type": "hello", "id": 1, "protocol": protocol, "token": token});
        assert_eq!(decode_json(&other), Err(IpcError::Protocol), "{protocol}");
    }
    let set = json!({"type": "setBalancing", "id": 4, "balancing": "maxSpeed"});
    let expected = AppMsg::SetBalancing {
        id: 4,
        balancing: Balancing::MaxSpeed,
    };
    assert_eq!(decode_json(&set).unwrap(), Some(expected));
}

#[test]
fn decoder_handles_split_and_batched_frames_and_stays_failed() {
    let mut bytes = encode(&AppMsg::Ping { id: 1 }).unwrap();
    bytes.extend(encode(&AppMsg::Stop { id: 2 }).unwrap());
    let mut decoder = Decoder::<AppMsg>::new();
    assert_eq!(decoder.feed(&bytes[..2]), Ok(None));
    assert_eq!(decoder.feed(&bytes[2..]), Ok(Some(AppMsg::Ping { id: 1 })));
    assert_eq!(decoder.feed(&[]), Ok(Some(AppMsg::Stop { id: 2 })));
    assert_eq!(decoder.feed(&[]), Ok(None));
    assert!(decoder.feed(&0u32.to_le_bytes()).is_err());
    assert!(
        decoder
            .feed(&encode(&AppMsg::Ping { id: 3 }).unwrap())
            .is_err()
    );
}

/// A full-size frame (JSON padded with spaces) of a `ping`.
fn max_ping_frame(id: u32) -> Vec<u8> {
    let mut body = format!("{{\"type\":\"ping\",\"id\":{id}}}").into_bytes();
    body.resize(MAX_FRAME, b' ');
    frame(&body)
}

#[test]
fn decoder_accepts_a_full_frame_batch_when_drained() {
    let mut decoder = Decoder::<AppMsg>::new();
    let mut batch = max_ping_frame(1);
    batch.extend(max_ping_frame(2));
    assert_eq!(batch.len(), MAX_BUFFERED);
    assert_eq!(decoder.feed(&batch), Ok(Some(AppMsg::Ping { id: 1 })));
    assert_eq!(decoder.feed(&[]), Ok(Some(AppMsg::Ping { id: 2 })));
    assert_eq!(decoder.feed(&[]), Ok(None));
    assert_eq!(
        decoder.feed(&max_ping_frame(3)),
        Ok(Some(AppMsg::Ping { id: 3 }))
    );
}

#[test]
fn decoder_fails_when_the_caller_does_not_drain() {
    let mut decoder = Decoder::<AppMsg>::new();
    let mut batch = max_ping_frame(1);
    batch.extend(max_ping_frame(2));
    assert_eq!(decoder.feed(&batch), Ok(Some(AppMsg::Ping { id: 1 })));
    // One frame is still buffered; two more on top pass the bound.
    assert_eq!(decoder.feed(&batch), Err(IpcError::Overflow));
    assert_eq!(decoder.feed(&[]), Err(IpcError::Overflow));
}

#[test]
fn token_equality_is_exact() {
    let token = Token("ab".repeat(32));
    assert_eq!(token, Token("ab".repeat(32)));
    assert_ne!(token, Token(format!("{}ac", "ab".repeat(31))));
    assert_ne!(token, Token("ab".repeat(31)));
    assert_ne!(token, Token(String::new()));
}

#[test]
fn helper_messages_use_contract_names() {
    let cases = [
        (
            HelperMsg::HelloOk {
                re: 1,
                protocol: 2,
                helper_version: "0.1.0".into(),
                recovered: false,
            },
            json!({"type": "helloOk", "re": 1, "protocol": 2, "helperVersion": "0.1.0", "recovered": false}),
        ),
        (
            HelperMsg::Pong {
                re: 5,
                state: HelperState::Paused,
                flows: 3,
                channel_bytes: vec![ChannelBytes {
                    luid: 7,
                    rx: 10,
                    tx: 2,
                }],
            },
            json!({"type": "pong", "re": 5, "state": "paused", "flows": 3,
                   "channelBytes": [{"luid": 7, "rx": 10, "tx": 2}]}),
        ),
        (
            HelperMsg::error(None, HelperErrorCode::InvalidChannels, "x"),
            json!({"type": "error", "re": null, "code": "invalid_channels", "detail": "x"}),
        ),
    ];
    for (msg, wire) in cases {
        let framed = encode(&msg).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&framed[4..]).unwrap(), wire);
        assert_eq!(Decoder::<HelperMsg>::new().feed(&framed), Ok(Some(msg)));
    }
}

#[test]
fn error_detail_is_capped_and_token_never_printed() {
    let HelperMsg::Error { detail, .. } =
        HelperMsg::error(Some(1), HelperErrorCode::BadState, &"é".repeat(500))
    else {
        panic!("error expected");
    };
    assert_eq!(detail.chars().count(), MAX_ERROR_DETAIL);
    let hello = AppMsg::Hello {
        id: 1,
        protocol: PROTOCOL,
        token: Token("cd".repeat(32)),
    };
    assert!(!format!("{hello:?}").contains("cdcd"));
}

#[test]
fn validate_specs_accepts_a_good_set() {
    assert_eq!(
        validate_specs(&[spec(1, 10, true), spec(2, 20, false)]),
        Ok(())
    );
}

#[test]
fn validate_specs_rejects_bad_sets() {
    let too_many: Vec<_> = (1..=17)
        .map(|i| spec(i, u32::try_from(i).unwrap(), i == 1))
        .collect();
    let mut light = spec(2, 20, false);
    light.weight = 0;
    let mut heavy = spec(2, 20, false);
    heavy.weight = MAX_WEIGHT + 1;
    let bad: [&[ChannelSpec]; 9] = [
        &[],
        &too_many,
        &[spec(0, 10, true)],
        &[spec(1, 0, true)],
        &[spec(1, 10, true), spec(1, 20, false)],
        &[spec(1, 10, true), spec(2, 10, false)],
        &[spec(1, 10, true), light],
        &[spec(1, 10, true), heavy],
        &[spec(1, 10, true), spec(2, 20, true)],
    ];
    for set in bad {
        assert!(validate_specs(set).is_err(), "{set:?}");
    }
    assert!(validate_specs(&[spec(1, 10, false)]).is_err());
}
