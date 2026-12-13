//! Builds quinn server and client configs: TLS 1.3 over rustls's ring provider (RFC 9001).

use std::sync::Arc;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{IdleTimeout, TransportConfig, VarInt};
use rustls::crypto::CryptoProvider;

use super::QuicConfig;
use super::pin::{CertificatePin, PinnedVerifier, generate_dev_certificate};
use crate::NetError;

/// The ring crypto provider; aws-lc is not allowed by the workspace's licence policy.
// rustls 0.23.48 deprecated it only for lacking post-quantum key exchange; ring is required here.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Wraps a TLS error with what was being built.
fn tls_error(what: &str, e: impl std::fmt::Display) -> NetError {
    NetError::Transport(format!("{what}: {e}"))
}

/// The QUIC transport parameters both sides use: keep-alive, idle timeout, stream limits.
fn transport_config(config: &QuicConfig) -> Result<Arc<TransportConfig>, NetError> {
    let idle = IdleTimeout::try_from(config.idle_timeout())
        .map_err(|e| NetError::Invalid(format!("idle timeout: {e}")))?;
    let reliable = u32::try_from(config.channels().reliable_count())
        .map_err(|_| NetError::Invalid("too many reliable channels".into()))?;
    let mut transport = TransportConfig::default();
    transport
        .max_idle_timeout(Some(idle))
        .keep_alive_interval(Some(config.keep_alive()))
        .max_concurrent_uni_streams(VarInt::from_u32(reliable))
        .max_concurrent_bidi_streams(VarInt::from_u32(0));
    Ok(Arc::new(transport))
}

/// A server config with a fresh development certificate, and the pin clients need.
pub(super) fn server_config(
    config: &QuicConfig,
) -> Result<(quinn::ServerConfig, CertificatePin), NetError> {
    let dev = generate_dev_certificate()?;
    let pin = CertificatePin::from_der(dev.cert.as_ref().to_vec())?;
    let tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| tls_error("server TLS versions", e))?
        .with_no_client_auth()
        .with_single_cert(vec![dev.cert], dev.key)
        .map_err(|e| tls_error("server certificate", e))?;
    let crypto = QuicServerConfig::try_from(tls).map_err(|e| tls_error("server QUIC crypto", e))?;
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    server.transport_config(transport_config(config)?);
    Ok((server, pin))
}

/// A client config that trusts exactly `pin`.
pub(super) fn client_config(
    config: &QuicConfig,
    pin: CertificatePin,
) -> Result<quinn::ClientConfig, NetError> {
    let provider = provider();
    let verifier = PinnedVerifier::new(pin, provider.signature_verification_algorithms);
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| tls_error("client TLS versions", e))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let crypto = QuicClientConfig::try_from(tls).map_err(|e| tls_error("client QUIC crypto", e))?;
    let mut client = quinn::ClientConfig::new(Arc::new(crypto));
    client.transport_config(transport_config(config)?);
    Ok(client)
}
