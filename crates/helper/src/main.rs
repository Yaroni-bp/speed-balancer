//! Elevated System-wide helper `sb-helper.exe` (contracts/helper-pipe.md, ARCHITECTURE §5).
//! `run`: verify → restore leftovers → pipe → session; `restore`: undo leftovers and exit.
#![warn(clippy::undocumented_unsafe_blocks)]

#[cfg(windows)]
mod args;
#[cfg(windows)]
mod flows;
#[cfg(windows)]
mod gate;
#[cfg(windows)]
mod owner;
#[cfg(windows)]
mod pipe_server;
#[cfg(windows)]
mod restore;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod snapshot;
#[cfg(windows)]
mod tun;
#[cfg(windows)]
mod watchdog;

use sb_core::ipc::exit;

#[cfg(windows)]
fn main() {
    // Before anything can load a DLL: only System32 and the helper's own (admin-only) dir.
    if winnet::process::harden_dll_search().is_err() {
        std::process::exit(i32::from(exit::ARGS));
    }
    std::process::exit(i32::from(app::run()));
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(i32::from(exit::ARGS));
}

#[cfg(windows)]
mod app {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU32;
    use std::sync::{Arc, Mutex, OnceLock};

    use anyhow::Context as _;
    use sb_core::api::Balancing;
    use sb_core::handoff::peer::APP_EXE;
    use sb_core::logfile::{LOG_KEEP_FILES, LOG_MAX_BYTES, RotatingWriter};
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::filter::LevelFilter;
    use winnet::elevate::WINTUN_DLL;
    use winnet::pipe_security::{self, ClientProcess};
    use winnet::statedir::{HelperLock, StateDir};

    use super::exit;
    use crate::args::{self, Command, RunArgs};
    use crate::flows;
    use crate::pipe_server::{self, Launch};
    use crate::restore::{self, DiskRestore};
    use crate::session::Ctx;

    const LOG_FILE: &str = "helper.log";
    const WORKER_THREADS: usize = 2;
    /// Crates whose level `SB_LOG` may raise; everything else (ipstack, tun-rs, tokio) stays at warn.
    const OWN_TARGETS: [&str; 3] = ["sb_helper", "winnet", "sb_core"];

    /// The verified state dir; also reached by the panic hook.
    static STATE: OnceLock<StateDir> = OnceLock::new();
    /// Held until exit; the panic hook restores only while this process owns it.
    static LOCK: OnceLock<HelperLock> = OnceLock::new();

    pub fn run() -> u8 {
        if !pipe_security::is_elevated().unwrap_or(false) {
            // Unelevated, the helper cannot write its log; the app records the exit code.
            return exit::ARGS;
        }
        let Some(dir) = open_state_dir() else {
            return exit::STATE_DIR;
        };
        init_logging(dir);
        install_panic_hook();
        let Some(cmd) = args::parse(std::env::args_os().skip(1)) else {
            tracing::warn!("bad arguments");
            return exit::ARGS;
        };
        if let Err(code) = take_lock(dir) {
            return code;
        }
        match cmd {
            Command::Restore => restore_cmd(dir),
            Command::Run(run) => run_cmd(run, dir),
        }
    }

    /// Checked before anything touches the network; failure leaves it untouched (exit 13).
    fn open_state_dir() -> Option<&'static StateDir> {
        match StateDir::open() {
            Ok(dir) => Some(STATE.get_or_init(|| dir)),
            Err(e) => {
                // Logs live in that dir, so this line can only go to stderr; the app logs exit 13.
                eprintln!("state dir rejected: {e}");
                None
            }
        }
    }

    /// One helper at a time, taken before any restore: a second one exits 14 without touching anything.
    fn take_lock(dir: &StateDir) -> Result<(), u8> {
        match dir.try_lock() {
            Ok(Some(lock)) => {
                let _ = LOCK.set(lock);
                Ok(())
            }
            Ok(None) => {
                tracing::warn!("another helper is running; exiting");
                Err(exit::BUSY)
            }
            Err(e) => {
                tracing::warn!(error = %e, "state dir rejected: cannot take the helper lock");
                Err(exit::STATE_DIR)
            }
        }
    }

    fn init_logging(dir: &StateDir) {
        let Ok(logs) = dir.logs_dir() else { return };
        let Ok(writer) = RotatingWriter::new(&logs, LOG_FILE, LOG_MAX_BYTES, LOG_KEEP_FILES) else {
            return;
        };
        let _ = tracing_subscriber::fmt()
            .with_writer(Mutex::new(writer))
            .with_ansi(false)
            .with_env_filter(log_filter())
            .try_init();
    }

    /// `SB_LOG` is read only as a plain level for our own crates: the log is Users-readable, and
    /// third-party debug targets would record per-flow addresses of all system traffic.
    fn log_filter() -> EnvFilter {
        let ours = std::env::var("SB_LOG")
            .ok()
            .and_then(|v| v.parse::<LevelFilter>().ok())
            .unwrap_or(LevelFilter::INFO);
        let mut filter = EnvFilter::new(LevelFilter::WARN.to_string());
        for target in OWN_TARGETS {
            if let Ok(directive) = format!("{target}={ours}").parse() {
                filter = filter.add_directive(directive);
            }
        }
        filter
    }

    /// A panic restores the network from the snapshot on disk, then aborts (no unwinding into a
    /// half-torn session). The payload is not logged.
    fn install_panic_hook() {
        std::panic::set_hook(Box::new(|info| {
            let at = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()));
            tracing::error!(location = ?at, "helper panicked; restoring the network");
            // Without the lock another helper may own the snapshot.
            if let (Some(dir), Some(_)) = (STATE.get(), LOCK.get()) {
                let _ = restore::from_disk(dir);
            }
            std::process::abort();
        }));
    }

    fn restore_cmd(dir: &StateDir) -> u8 {
        match restore::from_disk(dir) {
            Ok(DiskRestore::Clean | DiskRestore::Restored) => exit::OK,
            Ok(DiskRestore::OwnerAlive) => exit::RESTORE,
            Err(e) => {
                tracing::warn!(error = %e, "restore failed");
                exit::RESTORE
            }
        }
    }

    fn run_cmd(run: RunArgs, dir: &'static StateDir) -> u8 {
        let _span = tracing::info_span!("helper", session = %run.session).entered();
        let Some(own_dir) = own_dir() else {
            return exit::ARGS;
        };
        // Before trusting anything in it: a copied helper never went through the app's check.
        if !pipe_security::install_dir_is_safe(&own_dir, &[WINTUN_DLL, APP_EXE]) {
            tracing::warn!("unsafe_install_dir: helper dir is writable by non-admins");
            return exit::ARGS;
        }
        let Some(client) = verified_parent(run.parent_pid, &own_dir) else {
            return exit::ARGS;
        };
        let recovered = match restore::from_disk(dir) {
            Ok(DiskRestore::Clean) => false,
            Ok(DiskRestore::Restored) => true,
            // Another live helper owns the snapshot and the adapter GUID; starting would clobber both.
            Ok(DiskRestore::OwnerAlive) => return exit::RESTORE,
            Err(e) => {
                tracing::warn!(error = %e, "restore of leftovers failed");
                return exit::RESTORE;
            }
        };
        let ctx = Ctx {
            dir,
            own_dir,
            channels: flows::shared(Balancing::Compatible),
            flows: Arc::new(AtomicU32::new(0)),
        };
        let launch = Launch {
            pipe: run.pipe,
            client,
            token: run.token,
            recovered,
        };
        serve(ctx, launch)
    }

    fn serve(ctx: Ctx, launch: Launch) -> u8 {
        match runtime() {
            Ok(rt) => rt.block_on(pipe_server::serve(ctx, launch)),
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "startup failed");
                exit::ARGS
            }
        }
    }

    /// The helper's own runtime, built after the DLL search order is locked down.
    fn runtime() -> anyhow::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .enable_all()
            .build()
            .context("starting the tokio runtime")
    }

    /// The helper's own dir, from its own image path (never argv or the CWD).
    fn own_dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        exe.parent().map(PathBuf::from)
    }

    /// `--parent-pid` opened and held for the session; its image must be [`APP_EXE`] in our dir, the
    /// only client image the helper serves.
    fn verified_parent(pid: u32, own_dir: &std::path::Path) -> Option<ClientProcess> {
        let Ok(client) = ClientProcess::open(pid) else {
            tracing::warn!("client rejected: parent process not found");
            return None;
        };
        if !client.image_is(&own_dir.join(APP_EXE)).unwrap_or(false) {
            tracing::warn!("client rejected: parent image is not the app");
            return None;
        }
        Some(client)
    }
}
