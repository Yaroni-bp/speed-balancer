//! Compile-time network endpoints and health timing (ARCHITECTURE §10).

use std::time::Duration;

/// Health check + public IP in one bound request. IP literals, so a dead DNS on one channel
/// cannot mark every channel down; the second is the fallback.
pub const HEALTH_URLS: [&str; 2] = [
    "https://1.1.1.1/cdn-cgi/trace",
    "https://1.0.0.1/cdn-cgi/trace",
];
/// Line of the trace body that carries the public IP (FR-005).
pub const PUBLIC_IP_PREFIX: &str = "ip=";
/// Largest health response body we read.
pub const HEALTH_BODY_MAX_BYTES: usize = 4 * 1024;
pub const HEALTH_INTERVAL: Duration = Duration::from_secs(15);
/// Faster re-check while a channel is down (FR-002).
pub const HEALTH_INTERVAL_DOWN: Duration = Duration::from_secs(4);
