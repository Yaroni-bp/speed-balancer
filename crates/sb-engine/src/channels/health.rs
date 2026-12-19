//! Bound health probe: GET an IP-literal endpoint over the channel (FR-002); the body feeds FR-005.

use std::time::Duration;

use http_body_util::{BodyExt, Limited};
use hyper::header::HeaderMap;
use sb_core::settings::endpoints::HEALTH_BODY_MAX_BYTES;
use url::Url;

use super::public_ip::parse_trace;
use super::registry::HealthOutcome;
use crate::error::EngineError;
use crate::net::ChannelClient;

/// Endpoints in order; the first valid answer wins. `budget` bounds the whole probe (split across
/// endpoints), so a link that drops packets still gets re-checked on schedule. A bind failure stops early.
pub async fn probe(client: &ChannelClient, endpoints: &[Url], budget: Duration) -> HealthOutcome {
    let per_endpoint = budget / u32::try_from(endpoints.len().max(1)).unwrap_or(1);
    for url in endpoints {
        match tokio::time::timeout(per_endpoint, fetch(client, url)).await {
            Ok(Ok(body)) => return HealthOutcome::Ok(parse_trace(&body)),
            Ok(Err(EngineError::BindFailed)) => return HealthOutcome::BindFailed,
            _ => {}
        }
    }
    HealthOutcome::NoInternet
}

/// Any 2xx with a body of at most 4 KiB is a valid answer.
async fn fetch(client: &ChannelClient, url: &Url) -> Result<Vec<u8>, EngineError> {
    let response = client.get(url, HeaderMap::new()).await?;
    if !response.status().is_success() {
        return Err(EngineError::HttpStatus(response.status().as_u16()));
    }
    let body = Limited::new(response.into_body(), HEALTH_BODY_MAX_BYTES)
        .collect()
        .await
        .map_err(|_| EngineError::Internal("health body"))?;
    Ok(body.to_bytes().to_vec())
}
