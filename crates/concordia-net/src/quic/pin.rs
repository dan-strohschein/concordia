//! Development certificates: a self-signed certificate per server, pinned exactly by clients.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

use crate::NetError;

/// The largest certificate a pin accepts, in bytes.
const MAX_CERT_LEN: usize = 64 * 1024;
/// The name the development certificate is issued for, and clients dial.
pub(super) const DEV_SERVER_NAME: &str = "localhost";

/// The exact certificate (DER) a client accepts from its server.
#[derive(Clone, PartialEq, Eq)]
pub struct CertificatePin {
    der: Vec<u8>,
}

impl CertificatePin {
    /// Pins a DER certificate; errors on an empty or oversized one.
    pub fn from_der(der: Vec<u8>) -> Result<Self, NetError> {
        if der.is_empty() || der.len() > MAX_CERT_LEN {
            return Err(NetError::Invalid(format!(
                "a pinned certificate must be 1..={MAX_CERT_LEN} bytes of DER, got {}",
                der.len()
            )));
        }
        Ok(Self { der })
    }

    /// The pinned certificate's DER bytes.
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// A BLAKE3 fingerprint of the certificate, for display and comparison.
    pub fn fingerprint(&self) -> [u8; 32] {
        *blake3::hash(&self.der).as_bytes()
    }

    /// Whether `cert` is exactly the pinned certificate.
    fn matches(&self, cert: &CertificateDer<'_>) -> bool {
        cert.as_ref() == self.der.as_slice()
    }
}

impl std::fmt::Debug for CertificatePin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hex: String = self.fingerprint()[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        write!(f, "CertificatePin({hex}…)")
    }
}

/// A freshly generated self-signed certificate and its private key.
pub(super) struct DevCertificate {
    /// The certificate.
    pub cert: CertificateDer<'static>,
    /// Its PKCS#8 private key.
    pub key: PrivateKeyDer<'static>,
}

/// Generates a self-signed development certificate for [`DEV_SERVER_NAME`].
pub(super) fn generate_dev_certificate() -> Result<DevCertificate, NetError> {
    let certified = rcgen::generate_simple_self_signed(vec![DEV_SERVER_NAME.to_owned()])
        .map_err(|e| NetError::Transport(format!("generating the development certificate: {e}")))?;
    let key = PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der());
    Ok(DevCertificate {
        cert: certified.cert.der().clone(),
        key: PrivateKeyDer::Pkcs8(key),
    })
}

/// Accepts exactly the pinned certificate, ignoring CA chains and names; signatures still verify.
#[derive(Debug)]
pub(super) struct PinnedVerifier {
    pin: CertificatePin,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedVerifier {
    /// A verifier for `pin`, checking handshake signatures with `algorithms`.
    pub fn new(pin: CertificatePin, algorithms: WebPkiSupportedAlgorithms) -> Arc<Self> {
        Arc::new(Self { pin, algorithms })
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self.pin.matches(end_entity) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
