//! `%LOCALAPPDATA%\com.speedbalancer.app\logs\nmhost.log` (1 MB × 2): message type, result and
//! timing only, never content (native-messaging.md §Behaviour). Logging is best effort.

use std::io::Write;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use sb_core::logfile::RotatingWriter;
use winnet::process::local_app_data_dir;

const APP_DIR: &str = "com.speedbalancer.app";
const LOG_DIR: &str = "logs";
const LOG_FILE: &str = "nmhost.log";
const LOG_MAX_BYTES: u64 = 1024 * 1024;
const LOG_KEEP_FILES: u32 = 2;

pub struct Log(Option<RotatingWriter>);

pub fn open() -> Log {
    let dir = local_app_data_dir().map(|d| d.join(APP_DIR).join(LOG_DIR));
    let writer = dir.and_then(|d| RotatingWriter::new(&d, LOG_FILE, LOG_MAX_BYTES, LOG_KEEP_FILES));
    Log(writer.ok())
}

impl Log {
    /// `kind` and `result` are fixed names chosen by the host, never request data.
    pub fn line(&mut self, kind: &str, result: &str, started: Instant) {
        let Some(writer) = &mut self.0 else {
            return;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let ms = started.elapsed().as_millis();
        // A failed log write must never change the reply or the exit code.
        let _ = writeln!(writer, "{now} type={kind} result={result} ms={ms}");
    }
}
