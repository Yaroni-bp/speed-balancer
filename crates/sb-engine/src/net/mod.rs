//! Per-channel networking: bound dialer, rustls config, HTTP client per channel.

mod client;
mod dialer;
mod sync;
mod tls;

pub use client::{ChannelClient, Conn, client_for};
pub use dialer::{CONNECT_TIMEOUT, Dialer};
pub(crate) use sync::{lock, read, write};
pub use tls::{client_config, install_crypto_provider};
