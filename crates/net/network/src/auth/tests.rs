use super::*;
use crate::{
    Network,
    identity::key_of_certificate,
    lan::{LanConfig, LanNetwork, MemoryPeers},
    tls,
};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

const SECRET: DiscoverySecret = DiscoverySecret([17; 32]);

async fn device() -> (LanNetwork, Arc<MemoryPeers>, SocketAddr) {
    let peers = Arc::new(MemoryPeers::new());
    peers.set_secret(Some(SECRET));
    let net = LanNetwork::start(
        Identity::generate().unwrap(),
        peers.clone(),
        LanConfig::default(),
    )
    .await
    .unwrap();
    let address = (Ipv4Addr::LOCALHOST, net.local_addr().port()).into();
    (net, peers, address)
}

async fn connect(address: SocketAddr, alpn: &[u8]) -> tokio_rustls::client::TlsStream<TcpStream> {
    TlsConnector::from(Arc::new(tls::client_config(alpn).unwrap()))
        .connect(
            tls::server_name(),
            TcpStream::connect(address).await.unwrap(),
        )
        .await
        .unwrap()
}

async fn closed<S: AsyncRead + Unpin>(stream: &mut S) {
    let mut byte = [0];
    match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut byte)).await {
        Ok(Ok(0) | Err(_)) => {}
        other => panic!("expected closure without identity bytes: {other:?}"),
    }
}

#[tokio::test]
async fn outsiders_get_only_fresh_certificates_under_every_alpn() {
    let (net, _, address) = device().await;
    let mut certificates = Vec::new();
    for alpn in [tls::ALPN_SYNC, tls::ALPN_PAIR, tls::ALPN_HTTP1] {
        for _ in 0..2 {
            let mut stream = connect(address, alpn).await;
            let certificate = stream.get_ref().1.peer_certificates().unwrap()[0].clone();
            assert_ne!(key_of_certificate(&certificate), Some(net.identity().key()));
            assert!(!certificates.contains(&certificate));
            certificates.push(certificate);
            if alpn == tls::ALPN_SYNC {
                stream.write_all(&[0; 32]).await.unwrap();
                stream.flush().await.unwrap();
                closed(&mut stream).await;
            } else if alpn == tls::ALPN_PAIR {
                // No invitation: only an empty frame, never the permanent key.
                stream.write_all(&[0, 0]).await.unwrap();
                stream.flush().await.unwrap();
                let mut reply = [1; 2];
                stream.read_exact(&mut reply).await.unwrap();
                assert_eq!(reply, [0; 2]);
                closed(&mut stream).await;
            } else {
                stream
                    // This probe reads to EOF. Ticket connections otherwise stay open
                    // for another request.
                    .write_all(b"GET /ping HTTP/1.1\r\nHost: tape\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                let mut reply = String::new();
                stream.read_to_string(&mut reply).await.unwrap();
                assert!(reply.starts_with("HTTP/1.1 404"));
            }
        }
    }
}

#[tokio::test]
async fn membership_proof_cannot_be_replayed_or_reflected() {
    let (_net, _, address) = device().await;
    let mut first = connect(address, tls::ALPN_SYNC).await;
    let exporter = first
        .get_ref()
        .1
        .export_keying_material([0; 32], EXPORTER, None)
        .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, &SECRET.0);
    let proof = hmac::sign(&key, &message(b"client membership", &exporter));
    first.write_all(proof.as_ref()).await.unwrap();
    first.flush().await.unwrap();
    let mut response = [0; 32];
    first.read_exact(&mut response).await.unwrap();
    hmac::verify(&key, &message(b"server membership", &exporter), &response).unwrap();
    assert!(
        receive_identity(&mut first, &exporter, true)
            .await
            .is_some()
    );
    drop(first);
    let mut second = connect(address, tls::ALPN_SYNC).await;
    second.write_all(proof.as_ref()).await.unwrap();
    second.flush().await.unwrap();
    closed(&mut second).await;

    let mut third = connect(address, tls::ALPN_SYNC).await;
    let exporter = third
        .get_ref()
        .1
        .export_keying_material([0; 32], EXPORTER, None)
        .unwrap();
    let reflected = hmac::sign(&key, &message(b"server membership", &exporter));
    third.write_all(reflected.as_ref()).await.unwrap();
    third.flush().await.unwrap();
    closed(&mut third).await;
}

#[tokio::test]
async fn an_open_invitation_does_not_disclose_identity_to_a_wrong_code() {
    let (net, _, address) = device().await;
    let _invitation = net
        .invite(
            crate::pairing::InvitedLibrary {
                id: "library".into(),
                name: "Music".into(),
                inviter: tape_core::ops::DeviceId(1),
                secret: SECRET,
            },
            "Laptop",
            Ipv4Addr::new(10, 0, 0, 1),
        )
        .unwrap();
    let mut stream = connect(address, tls::ALPN_PAIR).await;
    let (_, spake) = spake2::Spake2::<spake2::Ed25519Group>::start_b(
        &spake2::Password::new(b"wrong code"),
        &spake2::Identity::new(b"tape inviter"),
        &spake2::Identity::new(b"tape joiner"),
    );
    stream
        .write_all(&(spake.len() as u16).to_le_bytes())
        .await
        .unwrap();
    stream.write_all(&spake).await.unwrap();
    stream.flush().await.unwrap();
    let length = stream.read_u16_le().await.unwrap();
    assert_eq!(length, 33, "only a SPAKE2 message precedes confirmation");
    let mut response = [0; 33];
    stream.read_exact(&mut response).await.unwrap();
    stream.write_all(&32u16.to_le_bytes()).await.unwrap();
    stream.write_all(&[0; 32]).await.unwrap();
    stream.flush().await.unwrap();
    closed(&mut stream).await;
}

#[tokio::test]
async fn stale_addresses_never_receive_the_clients_identity() {
    for member in [false, true] {
        let (client, peers, _) = device().await;
        let expected = Identity::generate().unwrap();
        let imposter = Identity::generate().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        peers.trust(expected.key(), Some(listener.local_addr().unwrap()));
        let server = tokio::spawn(async move {
            let acceptor = TlsAcceptor::from(Arc::new(tls::server_config().unwrap()));
            let mut stream = acceptor
                .accept(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let connection = stream.get_ref().1;
            assert!(connection.peer_certificates().is_none());
            let exporter = connection
                .export_keying_material([0; 32], EXPORTER, None)
                .unwrap();
            if member {
                membership(&mut stream, SECRET, &exporter, true)
                    .await
                    .unwrap();
                send_identity(&mut stream, &imposter, &exporter, true)
                    .await
                    .unwrap();
            } else {
                let mut proof = [0; 32];
                stream.read_exact(&mut proof).await.unwrap();
                // A non-member cannot produce the server membership tag.
                stream.write_all(&[0; 32]).await.unwrap();
                stream.flush().await.unwrap();
            }
            closed(&mut stream).await;
        });
        assert!(client.ping(&expected.peer_id()).await.is_err());
        server.await.unwrap();
    }
}

#[tokio::test]
async fn unknown_secret_holders_sync_but_removal_and_library_switch_revoke_open_connections() {
    let (server, server_peers, address) = device().await;
    let (client, client_peers, _) = device().await;
    client_peers.trust(server.identity().key(), Some(address));
    // The server never learned AddDevice(client).
    client.ping(server.local_peer()).await.unwrap();
    server_peers.forget(&client.identity().key());
    assert!(client.ping(server.local_peer()).await.is_err());
    server_peers.trust(client.identity().key(), None);
    client.ping(server.local_peer()).await.unwrap();
    server_peers.set_secret(Some(DiscoverySecret([99; 32])));
    assert!(client.ping(server.local_peer()).await.is_err());
}

#[test]
fn identity_proofs_are_bound_to_session_and_role() {
    let identity = Identity::generate().unwrap();
    let proof = identity
        .proof(&message(b"server identity", &[1; 32]))
        .unwrap();
    assert_eq!(
        verify_proof(&proof, &message(b"server identity", &[1; 32])),
        Some(identity.key())
    );
    assert!(verify_proof(&proof, &message(b"server identity", &[2; 32])).is_none());
    assert!(verify_proof(&proof, &message(b"client identity", &[1; 32])).is_none());
}

#[tokio::test]
async fn a_discovery_probe_never_discloses_the_clients_key_even_to_a_member() {
    let (client, _, _) = device().await;
    let server_identity = Identity::generate().unwrap();
    let server_key = server_identity.key();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let acceptor = TlsAcceptor::from(Arc::new(tls::server_config().unwrap()));
        let mut stream = acceptor
            .accept(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let connection = stream.get_ref().1;
        assert!(connection.peer_certificates().is_none());
        let exporter = connection
            .export_keying_material([0; 32], EXPORTER, None)
            .unwrap();
        membership(&mut stream, SECRET, &exporter, true)
            .await
            .unwrap();
        send_identity(&mut stream, &server_identity, &exporter, true)
            .await
            .unwrap();
        closed(&mut stream).await;
    });
    assert_eq!(client.probe(address, SECRET).await, Some(server_key));
    server.await.unwrap();
}
