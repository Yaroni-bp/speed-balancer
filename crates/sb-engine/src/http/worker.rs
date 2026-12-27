//! One stream: fetches ranges one after another over a keep-alive connection, writes them
//! positionally in ≥ 256 KiB batches and only then reports the bytes to the planner. Every chunk
//! goes to the ledger; at the channel's data cap the range returns to the queue (FR-011 path). A
//! connection the lane finds slow is replaced in place: same stream, same slot (FR-079). A failing
//! endpoint is left for another address or mirror the same way (FR-075, FR-077).

use std::fs::File;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_RANGE, ETAG, HeaderMap, HeaderValue, IF_RANGE, LAST_MODIFIED, RANGE};
use hyper::{Response, StatusCode};
use sb_core::api::ErrorCode;
use sb_core::resume::{Validators, contradicts};
use sb_core::segment::{Step, Work, WorkId};

use super::endpoints::{Lease, Source};
use super::file::write_at;
use super::lanes::{LaneConn, StreamSlot};
use super::probe::{MAX_SIZE, get_following, header_str, parse_content_range};
use super::shared::{ConnMeter, JobShared, Pull};
use crate::error::EngineError;
use crate::net::{ChannelClient, Conn};

/// Write coalescing: one positional write per this many received bytes.
const WRITE_BATCH: usize = 256 * 1024;
/// A response body that sends nothing for this long counts as a dead connection.
const BODY_IDLE: Duration = Duration::from_secs(30);
/// Wait for the end of a body whose bytes all arrived; a longer wait costs more than a redial.
const BODY_END: Duration = Duration::from_millis(500);
/// TCP + TLS handshake + response headers of one range request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(20);
/// Request line (`GET `, ` HTTP/1.1`, CRLF) around the target; `: ` + CRLF around each header.
const REQUEST_LINE_OVERHEAD: usize = 15;
const HEADER_OVERHEAD: usize = 4;
/// How often an idle stream asks the planner again.
const IDLE_POLL: Duration = Duration::from_millis(250);

/// Why a stream stopped.
pub(crate) enum StreamEnd {
    /// No more work (file complete, or the run is re-validating) or one stream too many.
    Finished,
    /// The server asked for fewer connections (429/503).
    Throttled(u16),
    Failed(EngineError),
}

/// Why a range was not fetched, by what is to blame.
enum Fault {
    /// Nothing the endpoint did: disk error, data cap.
    Stream(StreamEnd),
    /// Connecting, the answer or its body failed.
    Endpoint(EngineError),
    /// 429/503: the channel backs off.
    Throttled(u16),
    WrongFile {
        status: u16,
        addr: SocketAddr,
    },
}

/// How a request that did not fail ended.
enum Fetched {
    Range,
    /// The lane asked for a new connection; the step says whether the range was complete by then.
    Replaced(Step),
}

/// How reading a body ended.
enum BodyEnd {
    /// Read to its end, so its connection takes the next request.
    Whole,
    /// Stopped early: split, or a faster hedge won.
    Cut,
    Replaced(Step),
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

/// `next_data`, or `None` when the lane wants the connection replaced. Only the read is dropped then,
/// so no received data is lost.
async fn next_unless_replaced(
    body: &mut Incoming,
    meter: &ConnMeter,
) -> Option<Result<Option<Bytes>, EngineError>> {
    tokio::select! {
        biased;
        () = meter.replace.notified() => None,
        next = next_data(body) => Some(next),
    }
}

/// Whether a body with all its bytes received ends cleanly; more data, an error or silence is `false`.
async fn body_ended(body: &mut Incoming) -> bool {
    let end = tokio::time::timeout(BODY_END, next_data(body)).await;
    matches!(end, Ok(Ok(None)))
}

/// Positional write off the runtime; hands the buffer back for reuse.
async fn write_chunk(file: Arc<File>, data: Vec<u8>, offset: u64) -> Result<Vec<u8>, EngineError> {
    tokio::task::spawn_blocking(move || write_at(&file, &data, offset).map(|()| data))
        .await
        .map_err(|_| EngineError::Internal("write task failed"))?
        .map_err(EngineError::from)
}

/// Runs ranges for one channel until the planner has nothing left or a request fails in a way the
/// stream can't answer with another endpoint.
pub(crate) async fn run_ranges(
    job: Arc<JobShared>,
    client: ChannelClient,
    slot: StreamSlot,
) -> StreamEnd {
    let mut stream = RangeStream {
        lane_conn: LaneConn::open(slot.lane.clone()),
        job,
        client,
        slot,
        conn: None,
        lease: None,
    };
    loop {
        if stream.must_end() {
            return StreamEnd::Finished;
        }
        // Before the pull, so a stream that waits for an endpoint holds no range.
        let Some(lease) = stream.take_lease() else {
            stream.idle().await;
            continue;
        };
        let work = match stream.job.pull(stream.client.channel()) {
            Pull::Work(work) => work,
            Pull::Wait => {
                stream.lease = stream.conn.is_some().then_some(lease);
                stream.idle().await;
                continue;
            }
            Pull::Finished => return StreamEnd::Finished,
        };
        if let Some(end) = stream.run_work(lease, &work).await {
            return end;
        }
    }
}

struct RangeStream {
    job: Arc<JobShared>,
    client: ChannelClient,
    slot: StreamSlot,
    conn: Option<Conn>,
    /// Where `conn` goes; kept over a redial between ranges.
    lease: Option<Lease>,
    /// Counts `conn`; a redial between ranges keeps it.
    lane_conn: LaneConn,
}

impl RangeStream {
    /// Asked only between ranges, never inside one: the lane drains (FR-056), runs more streams than
    /// its target (FR-072), or the channel is at its cap (L04), which also stops the lane filling.
    fn must_end(&mut self) -> bool {
        if self.slot.lane.draining() || self.slot.leave_if_surplus() {
            return true;
        }
        let capped = self.job.ledger.is_stopped(self.client.channel());
        if capped {
            self.slot.lane.set_draining(true);
        }
        capped
    }

    fn renew_lane_conn(&mut self) {
        self.lane_conn = LaneConn::open(self.slot.lane.clone());
    }

    /// Nothing to do yet; the wait must not count as a slow connection.
    async fn idle(&mut self) {
        self.renew_lane_conn();
        tokio::time::sleep(IDLE_POLL).await;
    }

    /// The endpoint of the next request; leaves the current one when it went off or another has much
    /// less load. `None` = all of them rest.
    fn take_lease(&mut self) -> Option<Lease> {
        if let Some(mut lease) = self.lease.take() {
            let usable = lease.usable();
            if usable && !lease.rebalance() {
                return Some(lease);
            }
            self.conn = None;
            self.renew_lane_conn();
            if usable {
                return Some(lease);
            }
        }
        self.job.endpoints.lease(self.client.channel())
    }

    /// Fetches one range; `Some` when the stream must end.
    async fn run_work(&mut self, lease: Lease, work: &Work) -> Option<StreamEnd> {
        match self.fetch(&lease, work).await {
            Ok(Fetched::Range) => {
                self.job.complete(work.id);
                let lane = &self.slot.lane;
                lane.range_ok(&self.job, self.client.channel());
                self.lease = Some(lease);
                None
            }
            Ok(Fetched::Replaced(step)) => {
                lease.count_replaced();
                self.replaced(work.id, step);
                None
            }
            Err(fault) => {
                self.job.fail(work.id);
                self.renew_lane_conn();
                let end = self.on_fault(&lease, fault);
                if end.is_some() && self.job.ledger.is_stopped(self.client.channel()) {
                    self.slot.lane.set_draining(true);
                }
                end
            }
        }
    }

    /// Books a failure on the endpoint; `None` when the stream goes on with another one, unseen by
    /// the lane. With no other one its failures end the stream.
    fn on_fault(&self, lease: &Lease, fault: Fault) -> Option<StreamEnd> {
        match fault {
            Fault::Stream(end) => Some(end),
            Fault::Throttled(status) => {
                lease.strike();
                Some(StreamEnd::Throttled(status))
            }
            Fault::WrongFile { status, addr } => self.on_wrong_file(lease, status, addr),
            Fault::Endpoint(err) if lease.is_last_resort() => Some(StreamEnd::Failed(err)),
            Fault::Endpoint(err) => {
                lease.failed(&err);
                None
            }
        }
    }

    /// Other endpoints may still give the right file: only this one is dropped. When main has none
    /// left the file may have changed and the run is re-validated.
    fn on_wrong_file(&self, lease: &Lease, status: u16, addr: SocketAddr) -> Option<StreamEnd> {
        if lease.mark_wrong(addr) {
            self.job.request_revalidate(status);
            return Some(StreamEnd::Finished);
        }
        let (channel, source) = (self.client.channel(), lease.source.kind);
        tracing::info!(download_id = %self.job.download_id, %channel, ?source, status, "endpoint with another file dropped");
        lease
            .is_last_resort()
            .then(|| StreamEnd::Failed(ErrorCode::ConnectFailed.into()))
    }

    /// The slow connection is closed by now; what it left unfetched returns to the queue.
    fn replaced(&mut self, id: WorkId, step: Step) {
        match step {
            Step::Stop => self.job.complete(id),
            Step::Continue => self.job.fail(id),
        }
        self.renew_lane_conn();
        let channel = self.client.channel();
        tracing::info!(download_id = %self.job.download_id, %channel, "slow connection replaced");
    }

    async fn fetch(&mut self, lease: &Lease, work: &Work) -> Result<Fetched, Fault> {
        let source = &lease.source;
        let (conn, response) = self.request(lease, &work.range).await?;
        self.job
            .ledger
            .record(self.client.channel(), 0, request_bytes(source, &work.range));
        check_status(response.status())?;
        if !self.is_requested(source, &work.range, &response) {
            let (status, addr) = (response.status().as_u16(), conn.addr());
            return Err(Fault::WrongFile { status, addr });
        }
        match self.receive(lease, work, response.into_body()).await? {
            // Only a fully read response leaves the connection usable for the next range.
            BodyEnd::Whole => self.conn = Some(conn),
            BodyEnd::Cut => {}
            BodyEnd::Replaced(step) => return Ok(Fetched::Replaced(step)),
        }
        Ok(Fetched::Range)
    }

    /// The ranged GET within `HEADER_TIMEOUT`, so a peer that accepts TCP and goes silent frees the slot.
    async fn request(
        &mut self,
        lease: &Lease,
        range: &Range<u64>,
    ) -> Result<(Conn, Response<Incoming>), Fault> {
        tokio::time::timeout(HEADER_TIMEOUT, self.send(lease, range))
            .await
            .unwrap_or(Err(ErrorCode::ConnectFailed.into()))
            .map_err(Fault::Endpoint)
    }

    /// Sends the ranged GET; a kept-alive connection the server closed meanwhile is redialed once.
    async fn send(
        &mut self,
        lease: &Lease,
        range: &Range<u64>,
    ) -> Result<(Conn, Response<Incoming>), EngineError> {
        let url = &lease.source.url;
        let headers = range_headers(&lease.source, range);
        if let Some(mut conn) = self.conn.take()
            && let Ok(response) = conn.get(url, headers.clone()).await
        {
            return Ok((conn, response));
        }
        let mut conn = self.connect(lease).await?;
        let response = conn.get(url, headers).await?;
        Ok((conn, response))
    }

    async fn connect(&self, lease: &Lease) -> Result<Conn, EngineError> {
        let url = &lease.source.url;
        match lease.addr() {
            Some(addr) => self.client.connect_to(url, addr).await,
            None if lease.skips_wrong() => {
                let wrong = self.job.endpoints.wrong_addrs();
                self.client.connect_except(url, &wrong).await
            }
            None => self.client.connect(url).await,
        }
    }

    /// Only a 206 with exactly the requested Content-Range is accepted; a 200, a redirect or a
    /// shifted range is another file and its body is never written. Sources that may
    /// disagree are also compared by validators, each with its own.
    fn is_requested(
        &self,
        source: &Source,
        range: &Range<u64>,
        response: &Response<Incoming>,
    ) -> bool {
        let headers = response.headers();
        let got = header_str(headers, CONTENT_RANGE).and_then(parse_content_range);
        let exact = got.is_some_and(|r| {
            r.start == range.start
                && r.end == range.end
                && r.total.is_none_or(|t| Some(t) == self.job.size)
        });
        let compare = self.job.endpoints.compares(source);
        response.status() == StatusCode::PARTIAL_CONTENT
            && exact
            && !(compare && contradicts(&source.validators, &validators_of(headers)))
    }

    /// Reads the body. One that ends before the range is a failure. On a drop, a replacement or at
    /// the data cap the received bytes are written and the rest of the range goes back.
    async fn receive(
        &self,
        lease: &Lease,
        work: &Work,
        mut body: Incoming,
    ) -> Result<BodyEnd, Fault> {
        let id = work.id;
        // The requested length: a split lowers what the planner still expects, not what is sent.
        let wanted = work.range.end - work.range.start;
        let mut received = 0u64;
        let channel = self.client.channel();
        let meter = &self.lane_conn.meter;
        let mut buf = Vec::with_capacity(WRITE_BATCH);
        loop {
            let Some(next) = next_unless_replaced(&mut body, meter).await else {
                return Ok(BodyEnd::Replaced(self.flush(lease, id, &mut buf).await?));
            };
            let data = match next {
                Ok(Some(data)) => data,
                Ok(None) => break,
                Err(err) => {
                    self.flush(lease, id, &mut buf).await?;
                    return Err(Fault::Endpoint(err));
                }
            };
            received += data.len() as u64;
            let capped = self.job.ledger.record(channel, data.len() as u64, 0);
            let len = data.len() as u64;
            self.job.receive_rx(channel, len, Some(meter)).await;
            buf.extend_from_slice(&data);
            if capped {
                self.flush(lease, id, &mut buf).await?;
                return Err(Fault::Stream(StreamEnd::Finished));
            }
            if buf.len() >= WRITE_BATCH && self.flush(lease, id, &mut buf).await? == Step::Stop {
                let whole = received == wanted && body_ended(&mut body).await;
                return Ok(if whole { BodyEnd::Whole } else { BodyEnd::Cut });
            }
        }
        match self.flush(lease, id, &mut buf).await? {
            Step::Stop => Ok(BodyEnd::Whole),
            Step::Continue => Err(Fault::Endpoint(ErrorCode::ConnectFailed.into())),
        }
    }

    /// Only written bytes count as progress, so a failing disk or an empty answer never does.
    async fn flush(&self, lease: &Lease, id: WorkId, buf: &mut Vec<u8>) -> Result<Step, Fault> {
        let received = !buf.is_empty();
        let step = flush(&self.job, id, buf)
            .await
            .map_err(|err| Fault::Stream(StreamEnd::Failed(err)))?;
        if received {
            self.slot.lane.mark_progress();
            lease.clear_strikes();
        }
        Ok(step)
    }
}

/// Approximate size of the request a range costs (request line + headers), for the ledger's tx.
fn request_bytes(source: &Source, range: &Range<u64>) -> u64 {
    let headers: usize = range_headers(source, range)
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len() + HEADER_OVERHEAD)
        .sum();
    (source.url.as_str().len() + REQUEST_LINE_OVERHEAD + headers) as u64
}

fn range_headers(source: &Source, range: &Range<u64>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let value = format!("bytes={}-{}", range.start, range.end - 1);
    if let Ok(value) = HeaderValue::from_str(&value) {
        headers.insert(RANGE, value);
    }
    if let Some(validator) = &source.if_range {
        headers.insert(IF_RANGE, validator.clone());
    }
    source.ctx.apply(&source.url, &mut headers);
    headers
}

/// Error answers; every other status is judged by `is_requested`.
fn check_status(status: StatusCode) -> Result<(), Fault> {
    if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
        return Err(Fault::Throttled(status.as_u16()));
    }
    if status.is_client_error() || status.is_server_error() {
        return Err(Fault::Endpoint(EngineError::HttpStatus(status.as_u16())));
    }
    Ok(())
}

/// The size is not in it: `Content-Range` was compared already.
fn validators_of(headers: &HeaderMap) -> Validators {
    let text = |name| header_str(headers, name).map(str::to_owned);
    Validators {
        etag: text(ETAG),
        last_modified: text(LAST_MODIFIED),
        size: None,
    }
}

/// Writes the buffered bytes at the attempt's cursor, clipped to what it still has to fetch, then
/// advances the planner. `Stop` when the attempt is done, withdrawn or was clipped by a split.
async fn flush(job: &JobShared, id: WorkId, buf: &mut Vec<u8>) -> Result<Step, EngineError> {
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
        *buf = write_chunk(job.file.clone(), data, left.start).await?;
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
    let source = job.endpoints.main();
    let mut ctx = source.ctx.clone();
    let (_, response) = get_following(&client, &source.url, HeaderMap::new(), &mut ctx).await?;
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
            job.receive_rx(client.channel(), data.len() as u64, None)
                .await;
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
