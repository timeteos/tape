//! Connections without a client certificate (ADR 0005, section 5): they
//! reach ticket downloads and nothing else, and only a few at once.

#![cfg(feature = "lan")]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tape_network::identity::Identity;
use tape_network::lan::{LanConfig, LanNetwork, MemoryPeers};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

#[derive(Debug)]
struct Anything;

impl ServerCertVerifier for Anything {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

async fn server() -> (LanNetwork, SocketAddr) {
    let network = LanNetwork::start(
        Identity::generate().unwrap(),
        Arc::new(MemoryPeers::new()),
        LanConfig {
            port: 0,
            ..LanConfig::default()
        },
    )
    .await
    .unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, network.local_addr().port()));
    (network, address)
}

/// A TLS connection without a certificate, offering `alpn`.
async fn connect(
    address: SocketAddr,
    alpn: &[u8],
) -> std::io::Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anything))
        .with_no_client_auth();
    config.alpn_protocols = vec![alpn.to_vec()];
    let tcp = TcpStream::connect(address).await?;
    let name = ServerName::try_from("tape").unwrap();
    TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
}

/// Send a request and read what comes back (empty if the server closed).
async fn ask(stream: &mut tokio_rustls::client::TlsStream<TcpStream>, path: &str) -> String {
    let request = format!("GET {path} HTTP/1.1\r\nhost: tape\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return String::new();
    }
    let mut reply = vec![0; 1024];
    match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut reply)).await {
        Ok(Ok(read)) => String::from_utf8_lossy(&reply[..read]).into_owned(),
        _ => String::new(),
    }
}

#[tokio::test]
async fn without_a_certificate_only_ticket_downloads_answer() {
    let (_network, address) = server().await;
    // HTTP/1.1: answered, but nothing exists besides /t/.
    for path in ["/ping", "/p/tape.replication/3", "/t/token/00"] {
        let mut stream = connect(address, b"http/1.1").await.unwrap();
        let reply = ask(&mut stream, path).await;
        assert!(reply.starts_with("HTTP/1.1 404"), "{path}: {reply:?}");
    }
    // Syncing and pairing without a certificate: dropped.
    for alpn in [b"tape/1".as_slice(), b"tape-pair/2"] {
        let reply = match connect(address, alpn).await {
            Ok(mut stream) => ask(&mut stream, "/ping").await,
            Err(_) => String::new(),
        };
        assert!(
            reply.is_empty(),
            "{}: {reply:?}",
            String::from_utf8_lossy(alpn)
        );
    }
    // HTTP/2 is not offered to them.
    assert!(connect(address, b"h2").await.is_err());
}

#[tokio::test]
async fn only_a_few_anonymous_connections_are_served_at_once() {
    let (_network, address) = server().await;
    // Sixteen connections that say nothing hold every slot.
    let mut idle = Vec::new();
    for _ in 0..16 {
        idle.push(connect(address, b"http/1.1").await.unwrap());
    }
    // The next is closed without an answer.
    let mut extra = connect(address, b"http/1.1").await.unwrap();
    assert_eq!(ask(&mut extra, "/t/token/00").await, "");
    // Once they go, a new one is served.
    drop(idle);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut again = connect(address, b"http/1.1").await.unwrap();
    assert!(
        ask(&mut again, "/t/token/00")
            .await
            .starts_with("HTTP/1.1 404")
    );
}
