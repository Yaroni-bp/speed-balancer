//! Link probe: `GET Range: bytes=0-0` following redirects → name, size, range support, validators.

use std::time::Duration;

use hyper::body::Incoming;
use hyper::header::{
    CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderMap, HeaderName, HeaderValue,
    LAST_MODIFIED, LOCATION, RANGE,
};
use hyper::{Response, StatusCode};
use sb_core::api::{AppError, ChannelId, ErrorCode, HandoffId, LinkProbeReq, LinkProbeResult};
use sb_core::category::classify;
use sb_core::input::{SourceUrl, parse_url};
use sb_core::names::{FALLBACK_NAME, from_content_disposition, from_url_path};
use sb_core::redact::Redacted;
use url::Url;

use super::ctx::RequestCtx;
use super::file::dir_names;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::ids::uuid_v4;
use crate::net::{ChannelClient, client_for};
use crate::store::ValidatorsRecord;

/// Link check budget, redirects included (contract: `probe_timeout`).
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 10;
/// Larger sizes are rejected (SEC-AC): no real download is a petabyte.
pub(crate) const MAX_SIZE: u64 = 1 << 50;
const FIRST_BYTE: &str = "bytes=0-0";

/// What a probe learned about a link. `url` is what the user entered, `final_url` is after redirects.
#[derive(Clone)]
pub(crate) struct Probed {
    pub url: Url,
    pub final_url: Url,
    pub name: String,
    pub size: Option<u64>,
    pub ranges: bool,
    pub validators: ValidatorsRecord,
    /// The browser context and whether this run is still on the handed origin.
    pub ctx: RequestCtx,
    /// The offer this probe came from (`link_probe {handoffId}`); its end invalidates the token.
    pub handoff: Option<HandoffId>,
}

/// A parsed `Content-Range: bytes a-b/total` as a half-open range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContentRange {
    pub start: u64,
    pub end: u64,
    pub total: Option<u64>,
}

/// `bytes a-b/total` or `bytes a-b/*`; anything else is `None`.
pub(crate) fn parse_content_range(value: &str) -> Option<ContentRange> {
    let (span, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (a, b) = span.split_once('-')?;
    let start: u64 = a.parse().ok()?;
    let last: u64 = b.parse().ok()?;
    let total = match total {
        "*" => None,
        t => Some(t.parse::<u64>().ok()?),
    };
    let valid = start <= last && total.is_none_or(|t| last < t);
    if !valid {
        return None;
    }
    Some(ContentRange {
        start,
        end: last.checked_add(1)?,
        total,
    })
}

pub(crate) fn header_str(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Only plain web links may be fetched, on every redirect hop too.
fn check_scheme(url: &Url) -> Result<(), EngineError> {
    match url.scheme() {
        "http" | "https" if url.host().is_some() => Ok(()),
        _ => Err(ErrorCode::InvalidUrl.into()),
    }
}

/// An https link never continues over plain http (a network attacker could swap the file).
fn check_no_downgrade(from: &Url, to: &Url) -> Result<(), EngineError> {
    if from.scheme() == "https" && to.scheme() == "http" {
        return Err(ErrorCode::InvalidUrl.into());
    }
    Ok(())
}

/// GET following up to 10 redirects within `PROBE_TIMEOUT`; returns the final URL and response.
/// `ctx` adds the browser headers per hop and remembers whether the chain left the handed origin.
pub(crate) async fn get_following(
    client: &ChannelClient,
    url: &Url,
    headers: HeaderMap,
    ctx: &mut RequestCtx,
) -> Result<(Url, Response<Incoming>), EngineError> {
    tokio::time::timeout(PROBE_TIMEOUT, follow(client, url.clone(), headers, ctx))
        .await
        .map_err(|_| EngineError::Code(ErrorCode::ProbeTimeout))?
}

async fn follow(
    client: &ChannelClient,
    mut url: Url,
    headers: HeaderMap,
    ctx: &mut RequestCtx,
) -> Result<(Url, Response<Incoming>), EngineError> {
    for _ in 0..=MAX_REDIRECTS {
        check_scheme(&url)?;
        ctx.follow(&url);
        let mut hop = headers.clone();
        ctx.apply(&url, &mut hop);
        let response = client.get(&url, hop).await?;
        if !response.status().is_redirection() {
            return Ok((url, response));
        }
        let location = header_str(response.headers(), LOCATION).ok_or(ErrorCode::InvalidUrl)?;
        let next = url.join(location).map_err(|_| ErrorCode::InvalidUrl)?;
        check_no_downgrade(&url, &next)?;
        url = next;
    }
    Err(ErrorCode::TooManyRedirects.into())
}

/// Probes `url` over `channel`; `ctx` starts a new run at the handed URL.
pub(crate) async fn probe(
    engine: &Engine,
    url: &Url,
    channel: ChannelId,
    mut ctx: RequestCtx,
) -> Result<Probed, EngineError> {
    let client = client_for(engine.dialer(), channel);
    let mut headers = HeaderMap::new();
    headers.insert(RANGE, HeaderValue::from_static(FIRST_BYTE));
    let (final_url, response) = get_following(&client, url, headers, &mut ctx).await?;
    // The body (one byte, or a whole file from a no-range server) is never read.
    read_probe(url.clone(), final_url, &response, ctx)
}

fn read_probe(
    url: Url,
    final_url: Url,
    response: &Response<Incoming>,
    ctx: RequestCtx,
) -> Result<Probed, EngineError> {
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        return Err(EngineError::HttpStatus(status.as_u16()));
    }
    let headers = response.headers();
    let (size, ranges) = size_and_ranges(status, headers);
    if size.is_some_and(|s| s > MAX_SIZE) {
        return Err(EngineError::InvalidInput("sizeBytes"));
    }
    let name = header_str(headers, CONTENT_DISPOSITION)
        .and_then(from_content_disposition)
        .or_else(|| from_url_path(&final_url))
        .unwrap_or_else(|| FALLBACK_NAME.to_owned());
    let validators = ValidatorsRecord {
        etag: header_str(headers, ETAG).map(str::to_owned),
        last_modified: header_str(headers, LAST_MODIFIED).map(str::to_owned),
    };
    Ok(Probed {
        url,
        final_url,
        name,
        size,
        ranges,
        validators,
        ctx,
        handoff: None,
    })
}

/// A `206` for byte 0 with a known total means ranges work; otherwise Content-Length, one stream.
fn size_and_ranges(status: StatusCode, headers: &HeaderMap) -> (Option<u64>, bool) {
    if status == StatusCode::PARTIAL_CONTENT {
        let range = header_str(headers, CONTENT_RANGE).and_then(parse_content_range);
        return match range {
            Some(r) if r.start == 0 => (r.total, r.total.is_some_and(|t| t > 0)),
            _ => (None, false),
        };
    }
    let length = header_str(headers, CONTENT_LENGTH).and_then(|v| v.trim().parse().ok());
    (length, false)
}

impl Engine {
    /// Checks a link and caches the result under a token for `download_add` (10 min).
    /// With `handoffId`, the offer's browser context rides along only when `url` is the offer's URL.
    pub async fn link_probe(&self, req: LinkProbeReq) -> Result<LinkProbeResult, AppError> {
        let SourceUrl::Http(url) = parse_url(&req.url)? else {
            return Err(AppError::new(ErrorCode::InvalidUrl));
        };
        let ctx = match &req.handoff_id {
            Some(id) => self.handoff_ctx_for(id, &req.url)?,
            None => None,
        };
        let channel = super::probe_channel(self).ok_or(ErrorCode::NoChannels)?;
        let mut probed = probe(self, &url, channel, RequestCtx::start(ctx))
            .await
            .inspect_err(|e| {
                tracing::info!(url = %Redacted(&url), error = %e, "link probe failed");
            })?;
        probed.handoff = req.handoff_id.clone();
        let category = classify(&probed.name, &self.settings().categories);
        let suggestion = self.category_suggestion(category).await;
        let result = LinkProbeResult {
            token: uuid_v4()?,
            file_name: self.suggest_name(&suggestion.dir, &probed.name).await,
            size_bytes: probed.size,
            range_supported: probed.ranges,
            category,
            suggested_dir: suggestion.dir,
            dir_fallback: suggestion.fallback,
        };
        self.http.remember(result.token.clone(), probed);
        // The offer may have ended during the probe; the sweep forgets tokens only after remember.
        if let Some(id) = &req.handoff_id
            && self.handoff_ctx_for(id, &req.url).is_err()
        {
            self.http.forget_handoff(id);
            return Err(AppError::new(ErrorCode::NotFound));
        }
        Ok(result)
    }

    /// A free name in the suggested folder: list items and files already on disk count.
    async fn suggest_name(&self, dir: &str, wanted: &str) -> String {
        let mut existing = self.reserved_names(dir).await;
        let dir = std::path::PathBuf::from(dir);
        let on_disk = tokio::task::spawn_blocking(move || dir_names(&dir).unwrap_or_default())
            .await
            .unwrap_or_default();
        existing.extend(on_disk);
        sb_core::names::unique_name(&existing, wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_parses_only_exact_forms() {
        let r = parse_content_range("bytes 10-19/1000").unwrap();
        assert_eq!((r.start, r.end, r.total), (10, 20, Some(1000)));
        assert_eq!(parse_content_range("bytes 0-0/*").unwrap().total, None);
        for bad in [
            "bytes 5-4/10",
            "bytes 0-10/10",
            "items 0-1/2",
            "bytes */10",
            "bytes 0-1",
        ] {
            assert!(parse_content_range(bad).is_none(), "{bad}");
        }
        assert!(parse_content_range("bytes 0-18446744073709551615/*").is_none());
    }

    #[test]
    fn an_https_link_never_redirects_to_http() {
        let https = Url::parse("https://a.test/x").unwrap();
        let http = Url::parse("http://b.test/y").unwrap();
        assert!(check_no_downgrade(&https, &http).is_err());
        assert!(check_no_downgrade(&http, &https).is_ok());
        assert!(check_no_downgrade(&https, &https).is_ok());
    }

    #[test]
    fn redirect_targets_must_be_web_links() {
        assert!(check_scheme(&Url::parse("https://a.test/x").unwrap()).is_ok());
        for bad in ["ftp://a.test/x", "file:///etc/passwd", "data:text/plain,x"] {
            assert!(check_scheme(&Url::parse(bad).unwrap()).is_err(), "{bad}");
        }
    }
}
