//! Loopback fakes for tests and the smoke example (never in release builds): a `NetPlatform` whose
//! channels are 127.0.0.N source addresses, a local Range server, and recording `Shell`/`SystemMode`/`EventSink`.

mod ledger;
mod local;
mod net;
mod server;
mod system;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use ledger::Ledger;
pub use local::{FakeApps, FakeAutostart, FixedClock};
pub use net::FakeNet;
pub use server::{FILE_PATH, FileRequest, ServeMode, TRACE_PATH, TestServer};
pub use system::{FakeShell, FakeSystem, RecordingSink};

use sb_core::api::{ChannelId, Settings};

use crate::engine::{EngineConfig, Platform, Timing};

/// Intervals scaled down ~10× so timing tests finish in seconds.
pub fn fast_timing() -> Timing {
    Timing {
        health: Duration::from_millis(1_500),
        health_down: Duration::from_millis(400),
        health_timeout: Duration::from_millis(300),
        rescan: Duration::from_millis(500),
        stats_tick: Duration::from_millis(1_000),
        helper_stop: Duration::from_millis(500),
    }
}

/// A data dir under the system temp dir, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let suffix = crate::ids::random_hex(8).unwrap_or_default();
        let path = std::env::temp_dir().join(format!("sb-engine-{tag}-{suffix}"));
        let _ = std::fs::create_dir_all(&path);
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Everything a test needs: fakes, the server and a data dir.
pub struct Testkit {
    pub ledger: Arc<Ledger>,
    pub net: Arc<FakeNet>,
    pub server: TestServer,
    pub sink: Arc<RecordingSink>,
    pub shell: Arc<FakeShell>,
    pub system: Arc<FakeSystem>,
    pub clock: Arc<FixedClock>,
    pub autostart: Arc<FakeAutostart>,
    pub apps: Arc<FakeApps>,
    pub data_dir: TempDir,
}

impl Testkit {
    /// `channels` fake channels on 127.0.0.2.., each with its own public IP (198.51.100.N).
    pub async fn start(channels: u8) -> std::io::Result<Self> {
        let ledger = Arc::new(Ledger::default());
        let server = TestServer::start(ledger.clone()).await?;
        let net = Arc::new(FakeNet::new(ledger.clone()));
        for n in 1..=channels {
            let public = IpAddr::V4(Ipv4Addr::new(198, 51, 100, n));
            net.add_channel(n, public);
        }
        Ok(Self {
            ledger,
            net,
            server,
            sink: Arc::new(RecordingSink::default()),
            shell: Arc::new(FakeShell::default()),
            system: Arc::new(FakeSystem::default()),
            clock: Arc::new(FixedClock::new(0, crate::engine::now_ms())),
            autostart: Arc::new(FakeAutostart::default()),
            apps: Arc::new(FakeApps::default()),
            data_dir: TempDir::new("kit"),
        })
    }

    /// Another server on `ip` with the main one's port, as if one host had several addresses.
    pub async fn server_at(&self, ip: IpAddr) -> std::io::Result<TestServer> {
        let addr = SocketAddr::new(ip, self.server.addr().port());
        TestServer::start_at(self.ledger.clone(), addr).await
    }

    pub fn platform(&self) -> Platform {
        Platform {
            net: self.net.clone(),
            system: self.system.clone(),
            sink: self.sink.clone(),
            shell: self.shell.clone(),
            clock: self.clock.clone(),
            autostart: self.autostart.clone(),
            apps: self.apps.clone(),
        }
    }

    /// Health checks go to the local server; production timing (use `with_timing` to scale).
    pub fn config(&self) -> EngineConfig {
        let mut config = EngineConfig::new(self.data_dir.path().to_owned(), Settings::default());
        config.health_endpoints = vec![self.server.trace_url()];
        config
    }

    pub fn channel_ids(&self) -> Vec<ChannelId> {
        self.net.channel_ids()
    }
}
