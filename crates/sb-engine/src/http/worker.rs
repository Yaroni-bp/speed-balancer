//! One stream: fetches ranges one after another over a keep-alive connection, writes them
//! positionally in ≥ 256 KiB batches and only then reports the bytes to the planner. Every chunk
//! goes to the ledger; at the channel's data cap the range returns to the queue (FR-011 path).

use std::fs::File;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_RANGE, HeaderMap, HeaderValue, IF_RANGE, RANGE};
use hyper::{Response, StatusCode};
use sb_core::api::ErrorCode;
use sb_core::segment::{Step, Work, WorkId};

use super::file::write_at;
use super::lanes::LaneShared;
use super::probe::{MAX_SIZE, get_following, header_str, parse_content_range};
use super::shared::{JobShared, Pull};
use crate::error::EngineError;
use crate::net::{ChannelClient, Conn};

/// Write coalescing: one positional write per this many received bytes.
const WRITE_BATCH: usize = 256 * 1024;
/// A response body that sends nothing for this long counts as a dead connection.
const BODY_IDLE: Duration = Duration::from_secs(30);
/// TCP + TLS handshake + response headers of one range request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(20);
/// Request line (`GET `, ` HTTP/1.1`, CRLF) around the target; `: ` + CRLF around each header.
const REQUEST_LINE_OVERHEAD: usize = 15;
const HEADER_OVERHEAD: usize = 4;
/// How often an idle stream asks the planner again.
const IDLE_POLL: Duration = Duration::from_millis(250);

/// Why a stream stopped.
pub(crate) enum StreamEnd {
    /// No more work (file complete, or the run is re-validating).
    Finished,
    /// The server asked for fewer connections (429/503).
    Throttled(u16),
    Failed(EngineError),
}

/// The next body chunk; `None` at the end. A stall or a broken body is `connect_failed`.
async fn next_data(body: &mut Incoming) -> Result<Option<Bytes>, EngineError> {
    loop {
        let frame = match tokio::time::timeout(BODY_IDLE, body.frame()).await {
            Ok(Some(Ok(frame))) => frame,
            Ok(None) => return Ok(None),
            _ => return Err(ErrorCode::ConnectFailed.into()),
        };
        if let Ok(data) = frame.into_data() {
            return Ok(Some(data));
        }
    }
}

/// Positional write off the runtime; hands the buffer back for reuse.
async fn write_chunk(file: Arc<File>, data: Vec<u8>, offset: u64) -> Result<Vec<u8>, EngineError> {
    tokio::task::spawn_blocking(move || write_at(&file, &data, offset).map(|()| data))
        .await
        .map_err(|_| EngineError::Internal("write task failed"))?
        .map_err(EngineError::from)
}

/// Runs ranges for one channel until the planner has nothing left or a request fails.
pub(crate) async fn run_ranges(
    job: Arc<JobShared>,
    client: ChannelClient,
    lane: Arc<LaneShared>,
) -> StreamEnd {
    let mut stream = RangeStream {
        job,
        client,
        conn: None,
    };
    loop {
        // FR-056: a draining lane's stream ends between ranges, never inside one.
        if lane.draining() {
            return StreamEnd::Finished;
        }
        // L04: a capped channel takes no new range; the lane stops filling.
        if stream.job.ledger.is_stopped(stream.client.channel()) {
            lane.set_draining(true);
            return StreamEnd::Finished;
        }
        let work = match stream.job.pull(stream.client.channel()) {
            Pull::Work(work) => work,
            Pull::Wait => {
                tokio::time::sleep(IDLE_POLL).await;
                continue;
            }
            Pull::Finished => return StreamEnd::Finished,
        };
        match stream.fetch(&work).await {
            Ok(()) => {
                stream.job.complete(work.id);
                lane.range_ok(&stream.job, stream.client.channel());
            }
            Err(end) => {
                stream.job.fail(work.id);
                if stream.job.ledger.is_stopped(stream.client.channel()) {
                    lane.set_draining(true);
                }
                return end;
            }
        }
    }
}

struct RangeStream {
    job: Arc<JobShared>,
    client: ChannelClient,
    conn: Option<Conn>,
}

impl RangeStream {
    async fn fetch(&mut self, work: &Work) -> Result<(), StreamEnd> {
        let (conn, response) = self.request(&work.range).await?;
        self.job.ledger.record(
            self.client.channel(),
            0,
            request_bytes(&self.job, &work.range),
        );
        check_ranged(&self.job, &work.range, &response)?;
        let consumed = self.receive(work.id, response.into_body()).await?;
        // Only a fully read response leaves the connection usable for the next range.
        if consumed {
            self.conn = Some(conn);
        }
        Ok(())
    }

    /// The ranged GET within `HEADER_TIMEOUT`, so a peer that accepts TCP and goes silent frees the slot.
    async fn request(
        &mut self,
        range: &Range<u64>,
    ) -> Result<(Conn, Response<Incoming>), StreamEnd> {
        tokio::time::timeout(HEADER_TIMEOUT, self.send(range))
            .await
            .map_err(|_| StreamEnd::Failed(ErrorCode::ConnectFailed.into()))?
    }

    /// Sends the ranged GET; a kept-alive connection the server closed meanwhile is redialed once.
    async fn send(&mut self, range: &Range<u64>) -> Result<(Conn, Response<Incoming>), StreamEnd> {
        let headers = range_headers(&self.job, range);
        if let Some(mut conn) = self.conn.take()
            && let Ok(response) = conn.get(&self.job.url, headers.clone()).await
        {
            return Ok((conn, response));
        }
        let fresh = async {
            let mut conn = self.client.connect(&self.job.url).await?;
            let response = conn.get(&self.job.url, headers).await?;
            Ok::<_, EngineError>((conn, response))
        };
        fresh.await.map_err(StreamEnd::Failed)
    }

    /// Reads the body; `Ok(true)` when it was read to the end, `Ok(false)` when the attempt stopped
    /// early (split, or a faster hedge won). A body that ends before the range is a failure. At the
    /// data cap the received bytes are written and the rest of the range goes back (`Finished`).
    async fn receive(&self, id: WorkId, mut body: Incoming) -> Result<bool, StreamEnd> {
        let channel = self.client.channel();
        let mut buf = Vec::with_capacity(WRITE_BATCH);
        while let Some(data) = next_data(&mut body).await.map_err(StreamEnd::Failed)? {
            let capped = self.job.ledger.record(channel, data.len() as u64, 0);
            self.job.receive_rx(channel, data.len() as u64).await;
            buf.extend_from_slice(&data);
            if capped {
                flush(&self.job, id, &mut buf).await?;
                return Err(StreamEnd::Finished);
            }
            if buf.len() >= WRITE_BATCH && flush(&self.job, id, &mut buf).await? == Step::Stop {
                return Ok(false);
            }
        }
        match flush(&self.job, id, &mut buf).await? {
            Step::Stop => Ok(true),
            Step::Continue => Err(StreamEnd::Failed(ErrorCode::ConnectFailed.into())),
        }
    }
}

/// Approximate size of the request a range costs (request line + headers), for the ledger's tx.
fn request_bytes(job: &JobShared, range: &Range<u64>) -> u64 {
    let headers: usize = range_headers(job, range)
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len() + HEADER_OVERHEAD)
        .sum();
    (job.url.as_str().len() + REQUEST_LINE_OVERHEAD + headers) as u64
}

fn range_headers(job: &JobShared, range: &Range<u64>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let value = format!("bytes={}-{}", range.start, range.end - 1);
    if let Ok(value) = HeaderValue::from_str(&value) {
        headers.insert(RANGE, value);
    }
    if let Some(validator) = &job.if_range {
        headers.insert(IF_RANGE, validator.clone());
    }
    job.ctx.apply(&job.url, &mut headers);
    headers
}

/// Only a 206 with exactly the requested Content-Range is accepted; a 200, a redirect or a
/// shifted range re-validates the run and its body is never written.
fn check_ranged(
    job: &JobShared,
    range: &Range<u64>,
    response: &Response<Incoming>,
) -> Result<(), StreamEnd> {
    let status = response.status();
    if status == StatusCode::PARTIAL_CONTENT {
        let got = header_str(response.headers(), CONTENT_RANGE).and_then(parse_content_range);
        let exact = got.is_some_and(|r| {
            r.start == range.start
                && r.end == range.end
                && r.total.is_none_or(|t| Some(t) == job.size)
        });
        if exact {
            return Ok(());
        }
    } else if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
        return Err(StreamEnd::Throttled(status.as_u16()));
    } else if status.is_client_error() || status.is_server_error() {
        return Err(StreamEnd::Failed(EngineError::HttpStatus(status.as_u16())));
    }
    job.request_revalidate(status.as_u16());
    Err(StreamEnd::Finished)
}

/// Writes the buffered bytes at the attempt's cursor, clipped to what it still has to fetch, then
/// advances the planner. `Stop` when the attempt is done, withdrawn or was clipped by a split.
async fn flush(job: &JobShared, id: WorkId, buf: &mut Vec<u8>) -> Result<Step, StreamEnd> {
    let Some(left) = job.remaining(id) else {
        buf.clear();
        return Ok(Step::Stop);
    };
    let take = usize::try_from(left.end - left.start)
        .unwrap_or(usize::MAX)
        .min(buf.len());
    let clipped = take < buf.len();
    if take > 0 {
        let mut data = std::mem::take(buf);
        data.truncate(take);
        *buf = write_chunk(job.file.clone(), data, left.start)
            .await
            .map_err(StreamEnd::Failed)?;
    }
    buf.clear();
    let step = job.advance(id, take as u64);
    Ok(if clipped { Step::Stop } else { step })
}

/// No-range or unknown-size download: one plain GET on one channel, written from offset 0.
pub(crate) async fn run_sequential(
    job: Arc<JobShared>,
    client: ChannelClient,
) -> Result<(), EngineError> {
    job.reset_written();
    let mut ctx = job.ctx.clone();
    let (_, response) = get_following(&client, &job.url, HeaderMap::new(), &mut ctx).await?;
    let status = response.status();
    if status != StatusCode::OK {
        return Err(EngineError::HttpStatus(status.as_u16()));
    }
    let written = write_sequential(&job, &client, response.into_body()).await?;
    if job.size.is_some_and(|size| size != written) {
        return Err(ErrorCode::ConnectFailed.into());
    }
    job.mark_sequential_done();
    Ok(())
}

async fn write_sequential(
    job: &JobShared,
    client: &ChannelClient,
    mut body: Incoming,
) -> Result<u64, EngineError> {
    let limit = job.size.unwrap_or(MAX_SIZE);
    let mut offset = 0u64;
    let mut buf = Vec::with_capacity(WRITE_BATCH);
    loop {
        let data = next_data(&mut body).await?;
        let end = data.is_none();
        if let Some(data) = data {
            if job.ledger.record(client.channel(), data.len() as u64, 0) {
                return Err(ErrorCode::NoChannels.into());
            }
            job.receive_rx(client.channel(), data.len() as u64).await;
            buf.extend_from_slice(&data);
        }
        if offset + buf.len() as u64 > limit {
            return Err(EngineError::InvalidInput("sizeBytes"));
        }
        if !buf.is_empty() && (end || buf.len() >= WRITE_BATCH) {
            let len = buf.len() as u64;
            buf = write_chunk(job.file.clone(), std::mem::take(&mut buf), offset).await?;
            buf.clear();
            offset += len;
            job.add_written(len);
        }
        if end {
            return Ok(offset);
        }
    }
}
