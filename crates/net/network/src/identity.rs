//! This device's key pair, its certificate, and reading a peer's key from
//! its certificate (ADR 0004).
//!
//! A device has one P-256 key pair, kept by the app in its config store.
//! Its public key, compressed, is the [`DeviceKey`] recorded in libraries;
//! on the network the device is the [`PeerId`] "<the first 8 bytes of the
//! key's BLAKE3 hash, as 16 hex digits>", the same in all its libraries
//! (the device ids its operations carry are per library, and not derived
//! from the key). The certificate is self-signed: peers never check names
//! or dates, only that the key is the one they trust.

use std::fmt;

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tape_core::ops::DeviceKey;

use crate::PeerId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityError(pub String);

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "device identity: {}", self.0)
    }
}

impl std::error::Error for IdentityError {}

impl From<rcgen::Error> for IdentityError {
    fn from(error: rcgen::Error) -> Self {
        Self(error.to_string())
    }
}

/// This device's key pair and certificate.
#[derive(Clone)]
pub struct Identity {
    pkcs8: Vec<u8>,
    key: DeviceKey,
    certificate: CertificateDer<'static>,
}

impl Identity {
    /// A new key pair, drawn from the system's secure generator.
    pub fn generate() -> Result<Self, IdentityError> {
        let pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        Self::from_pair(pair)
    }

    /// The key pair stored by [`Identity::pkcs8`].
    pub fn from_pkcs8(der: &[u8]) -> Result<Self, IdentityError> {
        let der = PrivatePkcs8KeyDer::from(der);
        let pair = KeyPair::from_pkcs8_der_and_sign_algo(&der, &PKCS_ECDSA_P256_SHA256)?;
        Self::from_pair(pair)
    }

    fn from_pair(pair: KeyPair) -> Result<Self, IdentityError> {
        let key = compress(pair.public_key_raw())
            .ok_or_else(|| IdentityError("not an uncompressed P-256 public key".to_owned()))?;
        let params = CertificateParams::new(vec!["tape".to_owned()])?;
        let certificate = params.self_signed(&pair)?.der().clone();
        Ok(Self {
            pkcs8: pair.serialize_der(),
            key,
            certificate,
        })
    }

    /// The private key, to store (PKCS #8, DER). Secret.
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    pub fn key(&self) -> DeviceKey {
        self.key
    }

    pub fn peer_id(&self) -> PeerId {
        peer_id_of(&self.key)
    }

    pub(crate) fn certificate(&self) -> CertificateDer<'static> {
        self.certificate.clone()
    }

    pub(crate) fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.pkcs8.clone()))
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// How a device is named on the network: the first 8 bytes of its key's
/// BLAKE3 hash, as 16 hex digits.
pub fn peer_id_of(key: &DeviceKey) -> PeerId {
    let hash = blake3::hash(&key.0);
    let (first, _) = hash.as_bytes().split_first_chunk::<8>().expect("32 bytes");
    PeerId(format!("{:016x}", u64::from_be_bytes(*first)))
}

/// `0x04 || x || y` (65 bytes) to `0x02/0x03 || x` (33 bytes).
fn compress(uncompressed: &[u8]) -> Option<DeviceKey> {
    let (&[0x04], rest) = uncompressed.split_at_checked(1)? else {
        return None;
    };
    if rest.len() != 64 {
        return None;
    }
    let (x, y) = rest.split_at(32);
    let mut key = [0; 33];
    key[0] = 0x02 | (y[31] & 1);
    key[1..].copy_from_slice(x);
    Some(DeviceKey(key))
}

/// The DER prefix of a P-256 SubjectPublicKeyInfo, up to the point.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// The device key in a peer's certificate, if it holds a P-256 key. Says
/// nothing about whether the peer owns it: TLS checks that during the
/// handshake.
pub fn key_of_certificate(certificate: &CertificateDer<'_>) -> Option<DeviceKey> {
    let certificate = webpki::EndEntityCert::try_from(certificate).ok()?;
    let spki = certificate.subject_public_key_info();
    let point = spki.as_ref().strip_prefix(&P256_SPKI_PREFIX)?;
    compress(point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_survives_storage() {
        let identity = Identity::generate().unwrap();
        let restored = Identity::from_pkcs8(identity.pkcs8()).unwrap();
        assert_eq!(restored.key(), identity.key());
        assert!(identity.key().is_well_formed());
        let hash = blake3::hash(&identity.key().0);
        let expected = format!(
            "{:016x}",
            u64::from_be_bytes(hash.as_bytes()[..8].try_into().unwrap())
        );
        assert_eq!(identity.peer_id(), PeerId(expected));
    }

    #[test]
    fn two_identities_differ() {
        let a = Identity::generate().unwrap();
        let b = Identity::generate().unwrap();
        assert_ne!(a.key(), b.key());
    }

    #[test]
    fn the_certificate_carries_the_device_key() {
        let identity = Identity::generate().unwrap();
        assert_eq!(
            key_of_certificate(&identity.certificate()),
            Some(identity.key())
        );
        // A restored identity makes a new certificate with the same key.
        let restored = Identity::from_pkcs8(identity.pkcs8()).unwrap();
        assert_eq!(
            key_of_certificate(&restored.certificate()),
            Some(identity.key())
        );
    }

    #[test]
    fn garbage_is_not_a_key() {
        assert!(Identity::from_pkcs8(b"not a key").is_err());
        assert_eq!(
            key_of_certificate(&CertificateDer::from(b"junk".to_vec())),
            None
        );
        assert_eq!(compress(&[0x04; 10]), None);
        assert_eq!(compress(&[0x05; 65]), None);
    }

    #[test]
    fn debug_output_hides_the_private_key() {
        let identity = Identity::generate().unwrap();
        let debug = format!("{identity:?}");
        assert!(debug.contains("key"));
        assert!(!debug.contains("pkcs8"));
    }
}
