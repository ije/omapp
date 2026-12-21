use std::sync::{Arc, LazyLock};

#[expect(
  deprecated,
  reason = "Reuse the ring backend that WebCrypto already links"
)]
pub static PROVIDER: LazyLock<Arc<rustls::crypto::CryptoProvider>> =
  LazyLock::new(|| Arc::new(rustls::crypto::ring::default_provider()));

pub fn server() -> rustls::ConfigBuilder<rustls::ServerConfig, rustls::WantsVerifier> {
  rustls::ServerConfig::builder_with_provider(PROVIDER.clone())
    .with_safe_default_protocol_versions()
    .unwrap()
}
