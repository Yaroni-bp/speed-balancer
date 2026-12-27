//! Minimal local HTTP/1.1 server: a health trace endpoint and one Range-capable file with ETag and
//! Last-Modified, plus 429, no-range, wrong-Content-Range and gone modes. Test-only, keep-alive, GET only.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use url::Url;

use super::ledger::Ledger;
use crate::net::lock;

pub const TRACE_PATH: &str = "/cdn-cgi/trace";
pub const FILE_PATH: &str = "/file.bin";
const MAX_HEAD_BYTES: usize = 16 * 1024;
const CHUNK: usize = 64 * 1024;
const HEAD_END: &[u8] = b"\r\n\r\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeMode {
    Normal,
    /// Ignores Range: always 200 with the whole body, no `Accept-Ranges`.
    NoRanges,
    /// Every file request gets 429.
    TooManyRequests,
    /// 206 whose Content-Range is shifted by one byte from the request.
    WrongContentRange,
    /// 206 even when `If-Range` names another version of the file.
    IgnoresIfRange,
    /// Closes the connection on every file request, like a server that went away.
    Gone,
}

#[derive(Debug, Clone)]
struct FileState {
    data: Arc<Vec<u8>>,
    etag: String,
    last_modified: String,
}

struct Shared {
    ledger: Arc<Ledger>,
    file: Mutex<FileState>,
    version: Mutex<u64>,
    mode: Mutex<ServeMode>,
    /// Bytes per second per connection.
    throttle: Mutex<Option<u64>>,
    /// The same for chosen connections, by their number in `file_connections`.
    conn_throttle: Mutex<BTreeMap<usize, u64>>,
    /// File bodies being sent now, one per connection.
    transfers: AtomicUsize,
    /// Connections that asked for the file at least once.
    file_connections: AtomicUsize,
    drop_transfers: Notify,
    /// Where file requests are redirected to.
    redirect: Mutex<Option<Url>>,
    file_requests: Mutex<Vec<FileRequest>>,
}

/// Counts one running file body until dropped.
struct Transfer<'a>(&'a AtomicUsize);

impl<'a> Transfer<'a> {
    fn start(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn get<T: Clone>(m: &Mutex<T>) -> T {
    lock(m).clone()
}

fn set<T>(m: &Mutex<T>, value: T) {
    *lock(m) = value;
}

pub struct TestServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl TestServer {
    /// Listens on 127.0.0.1 (ephemeral port); the file starts empty.
    pub async fn start(ledger: Arc<Ledger>) -> io::Result<Self> {
        Self::start_at(ledger, SocketAddr::from(([127, 0, 0, 1], 0))).await
    }

    /// A server with its own file at `addr`.
    pub async fn start_at(ledger: Arc<Ledger>, addr: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            ledger,
            file: Mutex::new(file_state(Vec::new(), 0)),
            version: Mutex::new(0),
            mode: Mutex::new(ServeMode::Normal),
            throttle: Mutex::new(None),
            conn_throttle: Mutex::default(),
            transfers: AtomicUsize::new(0),
            file_connections: AtomicUsize::new(0),
            drop_transfers: Notify::new(),
            redirect: Mutex::new(None),
            file_requests: Mutex::default(),
        });
        let task = tokio::spawn(accept_loop(listener, shared.clone()));
        Ok(Self { addr, shared, task })
    }

    pub fn url(&self, path: &str) -> Url {
        let text = format!("http://{}{path}", self.addr);
        Url::parse(&text).unwrap_or_else(|_| unreachable!("loopback url is valid"))
    }

    pub fn trace_url(&self) -> Url {
        self.url(TRACE_PATH)
    }

    pub fn file_url(&self) -> Url {
        self.url(FILE_PATH)
    }

    /// The file under a host name (see `FakeNet::set_host`).
    pub fn file_url_on(&self, host: &str) -> Url {
        let text = format!("http://{host}:{}{FILE_PATH}", self.addr.port());
        Url::parse(&text).unwrap_or_else(|_| unreachable!("host url is valid"))
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// New content: ETag and Last-Modified change too.
    pub fn set_file(&self, data: Vec<u8>) {
        let mut version = lock(&self.shared.version);
        *version += 1;
        set(&self.shared.file, file_state(data, *version));
    }

    pub fn set_mode(&self, mode: ServeMode) {
        set(&self.shared.mode, mode);
    }

    pub fn set_throttle(&self, bytes_per_sec: Option<u64>) {
        set(&self.shared.throttle, bytes_per_sec);
    }

    /// Speed of the `number`-th connection that asks for the file (from 1), instead of the common one.
    pub fn set_connection_throttle(&self, number: usize, bytes_per_sec: u64) {
        lock(&self.shared.conn_throttle).insert(number, bytes_per_sec);
    }

    /// Connections sending a file body right now.
    pub fn transfers(&self) -> usize {
        self.shared.transfers.load(Ordering::Relaxed)
    }

    /// Connections so far that asked for the file, however many requests each one carried.
    pub fn file_connections(&self) -> usize {
        self.shared.file_connections.load(Ordering::Relaxed)
    }

    /// Every later file request is redirected to `to`.
    pub fn redirect_to(&self, to: Url) {
        set(&self.shared.redirect, Some(to));
    }

    /// Requests for the file so far, probes and redirected ones included.
    pub fn file_requests(&self) -> Vec<FileRequest> {
        get(&self.shared.file_requests)
    }

    /// Closes every connection that is sending a file body, all at once; new ones are served.
    pub fn drop_transfers(&self) {
        self.shared.drop_transfers.notify_waiters();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn file_state(data: Vec<u8>, version: u64) -> FileState {
    FileState {
        data: Arc::new(data),
        etag: format!("\"v{version}\""),
        last_modified: format!("Mon, 0{} Jan 2024 00:00:00 GMT", 1 + version % 9),
    }
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    while let Ok((stream, peer)) = listener.accept().await {
        tokio::spawn(serve_conn(shared.clone(), stream, peer.ip()));
    }
}

/// A request for the file as it arrived.
#[derive(Debug, Clone)]
pub struct FileRequest {
    /// Path and query.
    pub target: String,
    /// Lower-case names.
    pub headers: HashMap<String, String>,
}

struct Req {
    target: String,
    path: String,
    headers: HashMap<String, String>,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// The client side of one connection.
#[derive(Clone, Copy)]
struct Peer {
    src: IpAddr,
    /// Its number among the connections that asked for the file; 0 before it did.
    file_number: usize,
}

/// Requests from a dead link get the connection closed, like a broken upstream.
async fn serve_conn(shared: Arc<Shared>, mut stream: TcpStream, src: IpAddr) {
    let mut peer = Peer {
        src,
        file_number: 0,
    };
    while let Some((req, len)) = read_request(&mut stream).await {
        // Health attempts count even when the link then fails them.
        if req.path == TRACE_PATH {
            shared.ledger.record_trace(src);
        }
        if !shared.ledger.alive(src) {
            return;
        }
        if req.path == FILE_PATH && peer.file_number == 0 {
            peer.file_number = 1 + shared.file_connections.fetch_add(1, Ordering::Relaxed);
        }
        shared.ledger.add_tx(src, len as u64);
        let ok = match req.path.as_str() {
            TRACE_PATH => serve_trace(&shared, &mut stream, src).await,
            FILE_PATH => answer_file(&shared, &mut stream, peer, &req).await,
            _ => write_head(&mut stream, 404, &[], 0).await,
        };
        if ok.is_err() || req.header("connection") == Some("close") {
            return;
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> Option<(Req, usize)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(HEAD_END.len()).any(|w| w == HEAD_END) {
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_HEAD_BYTES {
            return None;
        }
    }
    let text = String::from_utf8(buf).ok()?;
    let mut lines = text.split("\r\n");
    let target = lines.next()?.split(' ').nth(1)?.to_owned();
    let path = target.split('?').next()?.to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let req = Req {
        target,
        path,
        headers,
    };
    Some((req, text.len()))
}

async fn serve_trace(shared: &Shared, stream: &mut TcpStream, src: IpAddr) -> io::Result<()> {
    let ip = shared
        .ledger
        .public_ip(src)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    let body = format!("h=testkit\nip={ip}\n").into_bytes();
    write_head(stream, 200, &[], body.len()).await?;
    stream.write_all(&body).await?;
    shared.ledger.add_rx(src, body.len() as u64);
    Ok(())
}

/// Records the request, then serves the file unless the server is gone or redirects.
async fn answer_file(
    shared: &Shared,
    stream: &mut TcpStream,
    peer: Peer,
    req: &Req,
) -> io::Result<()> {
    lock(&shared.file_requests).push(FileRequest {
        target: req.target.clone(),
        headers: req.headers.clone(),
    });
    if get(&shared.mode) == ServeMode::Gone {
        return Err(io::ErrorKind::ConnectionAborted.into());
    }
    if let Some(to) = get(&shared.redirect) {
        return write_head(stream, 302, &[("Location", to.into())], 0).await;
    }
    serve_file(shared, stream, peer, req).await
}

async fn serve_file(
    shared: &Shared,
    stream: &mut TcpStream,
    peer: Peer,
    req: &Req,
) -> io::Result<()> {
    let file = get(&shared.file);
    let mode = get(&shared.mode);
    if mode == ServeMode::TooManyRequests {
        return write_head(stream, 429, &[("Retry-After", "1".into())], 0).await;
    }
    let total = file.data.len() as u64;
    let mut headers = vec![
        ("ETag", file.etag.clone()),
        ("Last-Modified", file.last_modified.clone()),
    ];
    let ranged = takes_range(mode, req, &file);
    let range = req
        .header("range")
        .filter(|_| ranged)
        .and_then(|h| parse_range(h, total));
    let (status, body) = match range {
        Some(Ok(r)) => {
            let shift = u64::from(mode == ServeMode::WrongContentRange);
            let shown = format!("bytes {}-{}/{total}", r.start + shift, r.end - 1 + shift);
            headers.push(("Content-Range", shown));
            (206, r)
        }
        Some(Err(())) => {
            headers.push(("Content-Range", format!("bytes */{total}")));
            (416, 0..0)
        }
        None => (200, 0..total),
    };
    if mode != ServeMode::NoRanges {
        headers.push(("Accept-Ranges", "bytes".into()));
    }
    write_head(stream, status, &headers, (body.end - body.start) as usize).await?;
    let slice = file
        .data
        .get(body.start as usize..body.end as usize)
        .unwrap_or_default();
    send_body(shared, stream, peer, slice).await
}

/// Cut short by `drop_transfers`.
async fn send_body(
    shared: &Shared,
    stream: &mut TcpStream,
    peer: Peer,
    slice: &[u8],
) -> io::Result<()> {
    tokio::select! {
        () = shared.drop_transfers.notified() => Err(io::ErrorKind::ConnectionAborted.into()),
        sent = write_body(shared, stream, peer, slice) => sent,
    }
}

fn takes_range(mode: ServeMode, req: &Req, file: &FileState) -> bool {
    let same_file = req
        .header("if-range")
        .is_none_or(|v| v == file.etag || v == file.last_modified);
    match mode {
        ServeMode::NoRanges => false,
        ServeMode::IgnoresIfRange => true,
        _ => same_file,
    }
}

/// `bytes=a-b` or `bytes=a-` → half-open range; `Err` when unsatisfiable, `None` when not understood.
fn parse_range(header: &str, total: u64) -> Option<Result<Range<u64>, ()>> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let start: u64 = a.trim().parse().ok()?;
    let end = match b.trim() {
        "" => total,
        last => last.parse::<u64>().ok()?.saturating_add(1).min(total),
    };
    Some(if start < end { Ok(start..end) } else { Err(()) })
}

async fn write_head(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, String)],
    len: usize,
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        302 => "Found",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: {len}\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await
}

/// Ready once the client closed the connection, never if it sent another request.
async fn client_gone(stream: &TcpStream) {
    if matches!(stream.peek(&mut [0]).await, Ok(n) if n > 0) {
        std::future::pending::<()>().await;
    }
}

fn rate_of(shared: &Shared, peer: Peer) -> Option<u64> {
    let own = lock(&shared.conn_throttle).get(&peer.file_number).copied();
    own.or_else(|| get(&shared.throttle)).filter(|r| *r > 0)
}

/// Chunked so a killed link stops mid-body and the throttle applies.
async fn write_body(
    shared: &Shared,
    stream: &mut TcpStream,
    peer: Peer,
    slice: &[u8],
) -> io::Result<()> {
    let mut transfer = Some(Transfer::start(&shared.transfers));
    let mut left = slice.len();
    for chunk in slice.chunks(CHUNK) {
        if !shared.ledger.alive(peer.src) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        stream.write_all(chunk).await?;
        left -= chunk.len();
        // A client with the whole body may already redial during the last throttle sleep.
        if left == 0 {
            transfer.take();
        }
        shared.ledger.add_rx(peer.src, chunk.len() as u64);
        if let Some(rate) = rate_of(shared, peer) {
            let pause = Duration::from_secs_f64(chunk.len() as f64 / rate as f64);
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = client_gone(stream) => return Err(io::ErrorKind::ConnectionAborted.into()),
            }
        }
    }
    Ok(())
}
