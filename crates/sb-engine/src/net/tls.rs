use std::sync::{Arc, OnceLock};

use rustls::ClientConfig;
use rustls_platform_verifier::ConfigVerifierExt;

use crate::error::EngineError;

const ALPN_HTTP1: &[u8] = b"http/1.1";

/// Makes aws-lc-rs the process TLS provider; called at engine start and before the first TLS config.
pub fn install_crypto_provider() {
    // Err only means a provider is already installed, which is what we need.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// Process-wide TLS config: aws-lc-rs provider installed once, OS certificate store, verification always on.
/// Built on first HTTPS use, so plain-HTTP tests never touch the platform verifier.
pub fn client_config() -> Result<Arc<ClientConfig>, EngineError> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(config.clone());
    }
    install_crypto_provider();
    let mut config = ClientConfig::with_platform_verifier()?;
    config.alpn_protocols = vec![ALPN_HTTP1.to_vec()];
    Ok(CONFIG.get_or_init(|| Arc::new(config)).clone())
}
