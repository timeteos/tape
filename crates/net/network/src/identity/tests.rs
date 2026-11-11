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
