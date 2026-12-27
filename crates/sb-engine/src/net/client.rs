//! HTTP/1.1 client pinned to one channel: system DNS (D9) → bound TCP → optional rustls → hyper.
//! `Conn` is one keep-alive connection, so a download stream can reuse it for consecutive ranges.

use std::net::{IpAddr, SocketAddr};

use http_body_util::Empty;
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{HOST, HeaderMap, USER_AGENT};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use sb_core::api::{ChannelId, ErrorCode};
use sb_core::socks::check_destination;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use url::{Host, Url};

use super::Dialer;
use super::tls::client_config;
use crate::error::EngineError;

const HTTPS: &str = "https";
const HTTP: &str = "http";
const UA: &str = concat!("SpeedBalancer/", env!("CARGO_PKG_VERSION"));

/// Scheme, host and port a connection is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    https: bool,
    host: Host<String>,
    port: u16,
}

impl Origin {
    fn of(url: &Url) -> Result<Self, EngineError> {
        let https = match url.scheme() {
            HTTPS => true,
            HTTP => false,
            _ => return Err(ErrorCode::InvalidUrl.into()),
        };
        let host = url.host().ok_or(ErrorCode::InvalidUrl)?.to_owned();
        let port = url.port_or_known_default().ok_or(ErrorCode::InvalidUrl)?;
        Ok(Self { https, host, port })
    }

    /// `Host` header value (port only when not the default).
    fn authority(&self, url: &Url) -> String {
        match url.port() {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.to_string(),
        }
    }
}

/// Requests over one channel.
#[derive(Clone)]
pub struct ChannelClient {
    channel: ChannelId,
    dialer: Dialer,
}

/// The client for `channel` (`net::client_for`).
pub fn client_for(dialer: &Dialer, channel: ChannelId) -> ChannelClient {
    ChannelClient {
        channel,
        dialer: dialer.clone(),
    }
}

impl ChannelClient {
    pub fn channel(&self) -> &ChannelId {
        &self.channel
    }

    /// Opens a connection to the URL's origin: the first resolved address that accepts TCP. A failed
    /// bind ends it at once.
    pub async fn connect(&self, url: &Url) -> Result<Conn, EngineError> {
        let origin = Origin::of(url)?;
        let mut last = EngineError::Code(ErrorCode::ConnectFailed);
        for addr in self.resolve(&origin).await? {
            match self.dial(addr).await {
                Ok(tcp) => return secure(origin, tcp, addr).await,
                Err(EngineError::BindFailed) => return Err(EngineError::BindFailed),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// `connect` without the `skip` addresses. A failed bind (one IP family may be missing on the
    /// channel) is reported only when no other address failed otherwise.
    pub(crate) async fn connect_except(
        &self,
        url: &Url,
        skip: &[SocketAddr],
    ) -> Result<Conn, EngineError> {
        let origin = Origin::of(url)?;
        let mut last = None;
        for addr in self.resolve(&origin).await? {
            if skip.contains(&addr) {
                continue;
            }
            match self.dial(addr).await {
                Ok(tcp) => return secure(origin, tcp, addr).await,
                Err(EngineError::BindFailed) => last = last.or(Some(EngineError::BindFailed)),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or(ErrorCode::ConnectFailed.into()))
    }

    /// Opens a connection to one resolved address; `Host` and SNI still come from the URL.
    pub(crate) async fn connect_to(
        &self,
        url: &Url,
        addr: SocketAddr,
    ) -> Result<Conn, EngineError> {
        let origin = Origin::of(url)?;
        let tcp = self.dial(addr).await?;
        secure(origin, tcp, addr).await
    }

    /// The addresses of the URL's host that pass the destination rule, in resolver order.
    pub(crate) async fn resolve_safe(&self, url: &Url) -> Result<Vec<SocketAddr>, EngineError> {
        let mut addrs = self.resolve(&Origin::of(url)?).await?;
        let loopback_ok = self.dialer.allows_loopback();
        addrs.retain(|addr| check_target(*addr, loopback_ok).is_ok());
        Ok(addrs)
    }

    /// One-shot GET on a fresh connection.
    pub async fn get(
        &self,
        url: &Url,
        headers: HeaderMap,
    ) -> Result<Response<Incoming>, EngineError> {
        self.connect(url).await?.get(url, headers).await
    }

    /// Checked after DNS on every connection, so redirects and DNS rebinding can't reach local hosts.
    async fn dial(&self, addr: SocketAddr) -> Result<TcpStream, EngineError> {
        check_target(addr, self.dialer.allows_loopback())?;
        self.dialer.connect(&self.channel, addr).await
    }

    async fn resolve(&self, origin: &Origin) -> Result<Vec<SocketAddr>, EngineError> {
        let at_port = |ip| SocketAddr::new(ip, origin.port);
        let name = match &origin.host {
            Host::Ipv4(ip) => return Ok(vec![at_port(IpAddr::V4(*ip))]),
            Host::Ipv6(ip) => return Ok(vec![at_port(IpAddr::V6(*ip))]),
            Host::Domain(name) => name.as_str(),
        };
        if let Some(ips) = self.dialer.host_override(name) {
            return Ok(ips.into_iter().map(at_port).collect());
        }
        let found = tokio::net::lookup_host((name, origin.port))
            .await
            .map_err(|_| ErrorCode::DnsFailed)?;
        let addrs: Vec<SocketAddr> = found.collect();
        if addrs.is_empty() {
            return Err(ErrorCode::DnsFailed.into());
        }
        Ok(addrs)
    }
}

/// The T006 destination rule (no loopback, link-local, 0/8, multicast; LAN allowed) for HTTP.
/// `loopback_ok` exempts only 127/8 and ::1 (testkit), never link-local.
fn check_target(addr: SocketAddr, loopback_ok: bool) -> Result<(), EngineError> {
    if loopback_ok && is_loopback(addr.ip()) {
        return Ok(());
    }
    check_destination(addr).map_err(|_| ErrorCode::ConnectFailed.into())
}

fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// TLS when the origin asks for it, then the HTTP handshake.
async fn secure(origin: Origin, tcp: TcpStream, addr: SocketAddr) -> Result<Conn, EngineError> {
    let sender = if origin.https {
        let name = server_name(&origin.host)?;
        let tls = TlsConnector::from(client_config()?)
            .connect(name, tcp)
            .await?;
        handshake(tls).await?
    } else {
        handshake(tcp).await?
    };
    Ok(Conn {
        origin,
        addr,
        sender,
    })
}

fn server_name(host: &Host<String>) -> Result<ServerName<'static>, EngineError> {
    let name = match host {
        Host::Domain(d) => ServerName::try_from(d.clone()).map_err(|_| ErrorCode::InvalidUrl)?,
        Host::Ipv4(ip) => ServerName::IpAddress(IpAddr::V4(*ip).into()),
        Host::Ipv6(ip) => ServerName::IpAddress(IpAddr::V6(*ip).into()),
    };
    Ok(name)
}

async fn handshake<IO>(io: IO) -> Result<SendRequest<Empty<Bytes>>, EngineError>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, conn) = http1::handshake(TokioIo::new(io))
        .await
        .map_err(|_| ErrorCode::ConnectFailed)?;
    tokio::spawn(async move {
        // Ends when the peer closes or the sender is dropped; errors surface on the request side.
        let _ = conn.await;
    });
    Ok(sender)
}

/// One keep-alive HTTP/1.1 connection over a channel.
pub struct Conn {
    origin: Origin,
    addr: SocketAddr,
    sender: SendRequest<Empty<Bytes>>,
}

impl Conn {
    /// The server address it was opened to.
    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Whether `url` can go over this connection (same scheme, host and port).
    pub fn serves(&self, url: &Url) -> bool {
        Origin::of(url).is_ok_and(|o| o == self.origin)
    }

    /// GET `url` (same origin) with extra headers; waits until the previous response body was read.
    pub async fn get(
        &mut self,
        url: &Url,
        headers: HeaderMap,
    ) -> Result<Response<Incoming>, EngineError> {
        if !self.serves(url) {
            return Err(EngineError::Internal("conn origin mismatch"));
        }
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        let mut req = Request::get(target)
            .header(HOST, self.origin.authority(url))
            .header(USER_AGENT, UA)
            .body(Empty::new())
            .map_err(|_| ErrorCode::InvalidUrl)?;
        req.headers_mut().extend(headers);
        self.sender
            .ready()
            .await
            .map_err(|_| ErrorCode::ConnectFailed)?;
        self.sender
            .send_request(req)
            .await
            .map_err(|_| ErrorCode::ConnectFailed.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn local_and_link_local_targets_are_refused_lan_and_public_pass() {
        for bad in [
            "127.0.0.1:80",
            "169.254.169.254:80",
            "0.0.0.0:80",
            "[::1]:443",
            "[::ffff:127.0.0.1]:80",
            "[::ffff:169.254.169.254]:80",
            "[fe80::1]:80",
        ] {
            assert!(check_target(addr(bad), false).is_err(), "{bad}");
        }
        for ok in ["192.168.1.1:80", "10.0.0.5:8080", "93.184.216.34:443"] {
            assert!(check_target(addr(ok), false).is_ok(), "{ok}");
        }
    }

    #[test]
    fn the_testkit_exemption_covers_loopback_only() {
        assert!(check_target(addr("127.0.0.2:80"), true).is_ok());
        assert!(check_target(addr("[::1]:80"), true).is_ok());
        assert!(check_target(addr("169.254.169.254:80"), true).is_err());
        assert!(check_target(addr("[fe80::1]:80"), true).is_err());
    }
}
