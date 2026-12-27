use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use sb_core::api::{ChannelId, ErrorCode};
use sb_core::netplan::IpFamily;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::{TcpSocket, TcpStream};

use crate::error::EngineError;
use crate::platform::NetPlatform;

/// TCP connect budget per address.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens TCP connections pinned to one channel's adapter (FR-006).
#[derive(Clone)]
pub struct Dialer {
    platform: Arc<dyn NetPlatform>,
}

impl Dialer {
    pub fn new(platform: Arc<dyn NetPlatform>) -> Self {
        Self { platform }
    }

    /// Loopback targets are refused in production; the testkit's servers need them.
    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn allows_loopback(&self) -> bool {
        self.platform.allow_loopback()
    }

    #[cfg(not(any(test, feature = "testkit")))]
    pub(crate) fn allows_loopback(&self) -> bool {
        false
    }

    /// Addresses the testkit gives a host name; `None` = ask the system resolver.
    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn host_override(&self, host: &str) -> Option<Vec<IpAddr>> {
        self.platform.host_addrs(host)
    }

    #[cfg(not(any(test, feature = "testkit")))]
    pub(crate) fn host_override(&self, _host: &str) -> Option<Vec<IpAddr>> {
        None
    }

    /// Socket → platform bind to the channel → connect. A bind failure is `BindFailed` (channel skipped).
    pub async fn connect(
        &self,
        channel: &ChannelId,
        addr: SocketAddr,
    ) -> Result<TcpStream, EngineError> {
        let family = if addr.is_ipv4() {
            IpFamily::Ipv4
        } else {
            IpFamily::Ipv6
        };
        let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
        self.platform
            .bind(&socket, channel, family)
            .map_err(|_| EngineError::BindFailed)?;
        socket.set_nonblocking(true)?;
        let socket = TcpSocket::from_std_stream(socket.into());
        #[cfg(any(test, feature = "testkit"))]
        self.platform.dialing(addr);
        match tokio::time::timeout(CONNECT_TIMEOUT, socket.connect(addr)).await {
            Ok(Ok(stream)) => Ok(stream),
            _ => Err(ErrorCode::ConnectFailed.into()),
        }
    }
}
