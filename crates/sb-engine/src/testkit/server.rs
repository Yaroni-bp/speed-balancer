//! Minimal local HTTP/1.1 server: a health trace endpoint and one Range-capable file with ETag and
//! Last-Modified, plus 429, no-range and wrong-Content-Range modes. Test-only, keep-alive, GET only.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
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
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            ledger,
            file: Mutex::new(file_state(Vec::new(), 0)),
            version: Mutex::new(0),
            mode: Mutex::new(ServeMode::Normal),
            throttle: Mutex::new(None),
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

struct Req {
    path: String,
    headers: HashMap<String, String>,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// Requests from a dead link get the connection closed, like a broken upstream.
async fn serve_conn(shared: Arc<Shared>, mut stream: TcpStream, src: IpAddr) {
    while let Some((req, len)) = read_request(&mut stream).await {
        // Health attempts count even when the link then fails them.
        if req.path == TRACE_PATH {
            shared.ledger.record_trace(src);
        }
        if !shared.ledger.alive(src) {
            return;
        }
        shared.ledger.add_tx(src, len as u64);
        let ok = match req.path.as_str() {
            TRACE_PATH => serve_trace(&shared, &mut stream, src).await,
            FILE_PATH => serve_file(&shared, &mut stream, src, &req).await,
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
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Some((Req { path, headers }, text.len()))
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

async fn serve_file(
    shared: &Shared,
    stream: &mut TcpStream,
    src: IpAddr,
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
    let ranged = mode != ServeMode::NoRanges && if_range_matches(req, &file);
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
    write_body(shared, stream, src, slice).await
}

fn if_range_matches(req: &Req, file: &FileState) -> bool {
    req.header("if-range")
        .is_none_or(|v| v == file.etag || v == file.last_modified)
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

/// Chunked so a killed link stops mid-body and the throttle applies.
async fn write_body(
    shared: &Shared,
    stream: &mut TcpStream,
    src: IpAddr,
    slice: &[u8],
) -> io::Result<()> {
    for chunk in slice.chunks(CHUNK) {
        if !shared.ledger.alive(src) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        stream.write_all(chunk).await?;
        shared.ledger.add_rx(src, chunk.len() as u64);
        if let Some(rate) = get(&shared.throttle).filter(|r| *r > 0) {
            tokio::time::sleep(Duration::from_secs_f64(chunk.len() as f64 / rate as f64)).await;
        }
    }
    Ok(())
}
