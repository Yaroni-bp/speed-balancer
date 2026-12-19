//! The testkit Range server and keep-alive `Conn` behave as T008's download tests expect.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::{ACCEPT_RANGES, CONTENT_RANGE, ETAG, HeaderMap, HeaderValue, IF_RANGE, RANGE};
use hyper::{Response, StatusCode};
use sb_engine::net::{Conn, Dialer, client_for};
use sb_engine::testkit::{ServeMode, Testkit};

fn headers(pairs: &[(hyper::header::HeaderName, &str)]) -> HeaderMap {
    pairs
        .iter()
        .map(|(k, v)| (k.clone(), HeaderValue::from_str(v).unwrap()))
        .collect()
}

async fn body(response: Response<Incoming>) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

async fn conn(kit: &Testkit) -> Conn {
    let dialer = Dialer::new(kit.net.clone());
    let client = client_for(&dialer, kit.channel_ids()[0].clone());
    client.connect(&kit.server.file_url()).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ranges_validators_and_modes() {
    let kit = Testkit::start(1).await.unwrap();
    let data: Vec<u8> = (0..1_000u32).map(|i| (i % 251) as u8).collect();
    kit.server.set_file(data.clone());
    let url = kit.server.file_url();
    let mut conn = conn(&kit).await;

    let r = conn
        .get(&url, headers(&[(RANGE, "bytes=10-19")]))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.headers()[CONTENT_RANGE], "bytes 10-19/1000");
    assert_eq!(r.headers()[ACCEPT_RANGES], "bytes");
    let old_etag = r.headers()[ETAG].to_str().unwrap().to_owned();
    assert_eq!(body(r).await, data[10..20]);

    // Same connection again (keep-alive), after the content changed: stale If-Range → full 200.
    kit.server.set_file(data.clone());
    let stale = headers(&[(RANGE, "bytes=0-9"), (IF_RANGE, &old_etag)]);
    let r = conn.get(&url, stale).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(body(r).await.len(), 1_000);

    kit.server.set_mode(ServeMode::NoRanges);
    let r = conn
        .get(&url, headers(&[(RANGE, "bytes=0-9")]))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.headers().get(ACCEPT_RANGES).is_none());
    assert_eq!(body(r).await.len(), 1_000);

    kit.server.set_mode(ServeMode::WrongContentRange);
    let r = conn
        .get(&url, headers(&[(RANGE, "bytes=10-19")]))
        .await
        .unwrap();
    assert_eq!(r.headers()[CONTENT_RANGE], "bytes 11-20/1000");
    body(r).await;

    kit.server.set_mode(ServeMode::TooManyRequests);
    let r = conn.get(&url, HeaderMap::new()).await.unwrap();
    assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn killed_channel_cannot_connect_and_counts_bytes_while_alive() {
    let kit = Testkit::start(2).await.unwrap();
    kit.server.set_file(vec![1u8; 4096]);
    let ids = kit.channel_ids();
    let net: Arc<_> = kit.net.clone();
    let dialer = Dialer::new(net.clone());
    let client = client_for(&dialer, ids[1].clone());
    let r = client
        .get(&kit.server.file_url(), HeaderMap::new())
        .await
        .unwrap();
    assert_eq!(body(r).await.len(), 4096);
    let src = net.source_ip(&ids[1]).unwrap();
    assert!(kit.ledger.counters(src).unwrap().rx_bytes >= 4096);
    kit.net.kill(&ids[1]);
    let failed = client.connect(&kit.server.file_url()).await;
    assert!(matches!(failed, Err(sb_engine::EngineError::BindFailed)));
}
