//! TLS 1.3 encryption with fresh, throwaway certificates per connection.
//! Certificate verifiers check P-256 handshake signatures, not membership.
//! Permanent keys are exchanged only after application authentication (ADR 0004).

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, ServerConfig, SignatureScheme,
};

use crate::identity::{Identity, key_of_certificate};

/// Application protocols, negotiated in the TLS handshake (ALPN).
pub(crate) const ALPN_SYNC: &[u8] = b"tape/1";
pub(crate) const ALPN_PAIR: &[u8] = b"tape-pair/1";
/// What platform downloaders get: they present no certificate and only
/// reach ticket downloads ([`crate::files`]), over HTTP/1.1.
pub(crate) const ALPN_HTTP1: &[u8] = b"http/1.1";

/// Every certificate presents itself under this name; it is never checked.
pub(crate) const SERVER_NAME: &str = "tape";

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(crate) fn server_config() -> Result<ServerConfig, Error> {
    let identity = Identity::generate().map_err(|e| Error::General(e.to_string()))?;
    let provider = provider();
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![identity.certificate()], identity.private_key())?;
    config.alpn_protocols = vec![ALPN_SYNC.to_vec(), ALPN_PAIR.to_vec(), ALPN_HTTP1.to_vec()];
    Ok(config)
}

pub(crate) fn client_config(alpn: &[u8]) -> Result<ClientConfig, Error> {
    let provider = provider();
    let verifier = Arc::new(AnyDeviceKey {
        algorithms: provider.signature_verification_algorithms,
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = vec![alpn.to_vec()];
    Ok(config)
}

pub(crate) fn server_name() -> ServerName<'static> {
    ServerName::try_from(SERVER_NAME).expect("a valid DNS name")
}

/// Accepts a certificate if it holds a P-256 key; checks the handshake
/// signature for real.
#[derive(Debug)]
struct AnyDeviceKey {
    algorithms: WebPkiSupportedAlgorithms,
}

impl AnyDeviceKey {
    fn check(certificate: &CertificateDer<'_>) -> Result<(), Error> {
        key_of_certificate(certificate)
            .map(drop)
            .ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))
    }

    fn verify13(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, certificate, signature, &self.algorithms)
    }
}

impl ServerCertVerifier for AnyDeviceKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Self::check(end_entity).map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("only TLS 1.3 is used".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.verify13(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}
