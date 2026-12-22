//! The TLS configuration of every client.
//!
//! Left to itself, reqwest 0.13 verifies servers with the platform's
//! certificate store and panics unless the process installed a crypto
//! provider. The SDK depends on neither: it trusts the compiled-in Mozilla
//! roots, so it works without `ca-certificates`, and brings its own provider.

use std::sync::Arc;

use rustls::crypto::{ring, CryptoProvider};
use rustls::{ClientConfig, RootCertStore};

/// The configuration for `reqwest::ClientBuilder::tls_backend_preconfigured`.
///
/// Uses the process-wide provider if the application installed one and ring
/// otherwise; never installs any. Fails when an installed provider supports
/// neither TLS 1.2 nor TLS 1.3.
pub(crate) fn client_config() -> Result<ClientConfig, rustls::Error> {
    let provider = CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(ring_provider);
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    // reqwest leaves the ALPN of a preconfigured backend alone. The SDK does
    // not enable HTTP/2, so this is the only protocol to offer.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

#[expect(
    deprecated,
    reason = "deprecated for lacking post-quantum key exchange; the alternative, aws-lc-rs, needs a C toolchain"
)]
fn ring_provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}
