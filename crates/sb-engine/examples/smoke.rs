//! Engine smoke (`cargo run -p sb-engine --features testkit --example smoke`): two loopback channels
//! download a local Range file; exit 0 only when SHA-256 matches and both channels carried bytes.

use std::process::ExitCode;

#[cfg(feature = "testkit")]
mod smoke {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use aws_lc_rs::digest::{SHA256, digest};
    use sb_core::api::{
        AddSource, ChannelHealth, DownloadAddReq, DownloadState, DownloadSummary, LinkProbeReq,
    };
    use sb_engine::Engine;
    use sb_engine::platform::EngineEvent;
    use sb_engine::testkit::{TempDir, Testkit};

    const SIZE: usize = 16 * 1024 * 1024;
    const DEADLINE: Duration = Duration::from_secs(90);
    const POLL: Duration = Duration::from_millis(50);

    fn data() -> Vec<u8> {
        (0..SIZE)
            .map(|i| (i.wrapping_mul(31) % 251) as u8)
            .collect()
    }

    async fn wait(what: &str, mut ok: impl FnMut() -> bool) -> Result<(), String> {
        let start = Instant::now();
        while !ok() {
            if start.elapsed() > DEADLINE {
                return Err(format!("timed out waiting for {what}"));
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(())
    }

    pub async fn run() -> Result<(), String> {
        let kit = Testkit::start(2).await.map_err(|e| e.to_string())?;
        let source = data();
        kit.server.set_file(source.clone());
        let engine = start_engine(&kit).await?;
        let save = TempDir::new("smoke");
        let done = download(&engine, &kit, &save).await?;
        let file = std::fs::read(save.path().join(&done.name)).map_err(|e| e.to_string())?;
        let same = digest(&SHA256, &file).as_ref() == digest(&SHA256, &source).as_ref();
        let carried = kit.channel_ids().iter().all(|id| {
            let src = kit.net.source_ip(id);
            src.and_then(|ip| kit.ledger.counters(ip))
                .is_some_and(|c| c.rx_bytes > 1024 * 1024)
        });
        engine.shutdown();
        match (same, carried) {
            (true, true) => Ok(()),
            (false, _) => Err("hash mismatch".into()),
            (true, false) => Err("a channel carried no bytes".into()),
        }
    }

    /// An engine on the kit's channels, once both are healthy.
    async fn start_engine(kit: &Testkit) -> Result<Arc<Engine>, String> {
        let engine = Engine::new(kit.platform(), kit.config())
            .await
            .map_err(|e| e.to_string())?;
        engine.start();
        let healthy = || {
            engine
                .channels()
                .iter()
                .filter(|c| c.health == ChannelHealth::Ok)
                .count()
        };
        wait("2 healthy channels", || healthy() == 2).await?;
        Ok(engine)
    }

    /// Probes and adds the kit's file into `save`, then waits for the completed summary.
    async fn download(
        engine: &Arc<Engine>,
        kit: &Testkit,
        save: &TempDir,
    ) -> Result<DownloadSummary, String> {
        let url = kit.server.file_url().to_string();
        let probe = engine
            .link_probe(LinkProbeReq {
                url,
                handoff_id: None,
            })
            .await
            .map_err(|e| format!("probe: {e:?}"))?;
        let req = DownloadAddReq {
            source: AddSource::Http {
                token: probe.token,
                mirrors: None,
            },
            save_dir: save.path().to_string_lossy().into_owned(),
            channel_ids: kit.channel_ids(),
        };
        let item = engine
            .download_add(req)
            .await
            .map_err(|e| format!("add: {e:?}"))?;
        let mut last = None;
        wait("download to finish", || {
            last = latest(kit, &item.id);
            last.as_ref()
                .is_some_and(|s| matches!(s.state, DownloadState::Completed | DownloadState::Error))
        })
        .await?;
        last.filter(|s| s.state == DownloadState::Completed)
            .ok_or_else(|| "download ended in error".to_owned())
    }

    /// The item's latest summary from the recorded `download:changed` events.
    fn latest(kit: &Testkit, id: &str) -> Option<DownloadSummary> {
        kit.sink
            .events()
            .into_iter()
            .rev()
            .find_map(|(_, e)| match e {
                EngineEvent::DownloadChanged(s) if s.id == id => Some(s),
                _ => None,
            })
    }
}

#[cfg(feature = "testkit")]
#[tokio::main]
async fn main() -> ExitCode {
    match smoke::run().await {
        Ok(()) => {
            println!("engine smoke: OK (2 channels, SHA-256 equal)");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("engine smoke: FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(feature = "testkit"))]
fn main() -> ExitCode {
    eprintln!("engine smoke needs --features testkit");
    ExitCode::FAILURE
}
