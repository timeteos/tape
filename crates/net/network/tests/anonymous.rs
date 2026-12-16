//! Connections without application authentication (ADR 0005, section 5): they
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
        LanConfig::default(),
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
async fn without_application_authentication_only_ticket_downloads_answer() {
    let (_network, address) = server().await;
    // HTTP/1.1: answered, but nothing exists besides /t/.
    for path in ["/ping", "/p/tape.replication/1", "/t/token/00"] {
        let mut stream = connect(address, b"http/1.1").await.unwrap();
        let reply = ask(&mut stream, path).await;
        assert!(reply.starts_with("HTTP/1.1 404"), "{path}: {reply:?}");
    }
    // Syncing and pairing without their application proofs: dropped.
    for alpn in [b"tape/1".as_slice(), b"tape-pair/1"] {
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

#[tokio::test]
async fn third_downloader_makes_progress_when_keep_alive_slots_are_saturated() {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tape_core::ops::BlobId;
    use tape_network::files::{FilesFuture, Tickets, ticket_path};

    struct OneFile {
        blob: BlobId,
        path: PathBuf,
    }

    impl Tickets for OneFile {
        fn redeem(&self, token: &str, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>> {
            let found = (token == "ok" && blob == self.blob).then(|| self.path.clone());
            Box::pin(async move { found })
        }
    }

    let (network, address) = server().await;
    let body = b"cover-bytes-for-fairness-check";
    let file_path =
        std::env::temp_dir().join(format!("tape-anon-fairness-{}.bin", std::process::id()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(file_path.clone());
    std::fs::write(&file_path, body).unwrap();
    let blob = BlobId(*blake3::hash(body).as_bytes());
    let path = ticket_path("ok", blob);
    network.serve_tickets(Some(Arc::new(OneFile {
        blob,
        path: file_path,
    })));

    async fn ask_full(
        stream: &mut tokio_rustls::client::TlsStream<TcpStream>,
        path: &str,
        body_len: usize,
    ) -> String {
        let request = format!("GET {path} HTTP/1.1\r\nhost: tape\r\n\r\n");
        if stream.write_all(request.as_bytes()).await.is_err() {
            return String::new();
        }
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                && buf.len() >= split + 4 + body_len
            {
                break;
            }
            match tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
                Ok(Ok(0)) | Err(_) | Ok(Err(_)) => break,
                Ok(Ok(n)) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    // 16 persistent keep-alive workers (equivalent to two busy desktop
    // downloaders at 8 connections each) saturate every anonymous slot.
    let stop = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(tokio::sync::Barrier::new(17));
    let mut busy = Vec::new();
    for _ in 0..16 {
        let stop = Arc::clone(&stop);
        let ready = Arc::clone(&ready);
        let path = path.clone();
        busy.push(tokio::spawn(async move {
            let mut stream = connect(address, b"http/1.1").await.unwrap();
            let first = ask_full(&mut stream, &path, body.len()).await;
            assert!(
                first.starts_with("HTTP/1.1 200")
                    && first.ends_with("cover-bytes-for-fairness-check"),
                "warmup failed: {first:?}"
            );
            ready.wait().await;
            while !stop.load(Ordering::Relaxed) {
                let reply = ask_full(&mut stream, &path, body.len()).await;
                if reply.is_empty() || reply.to_ascii_lowercase().contains("connection: close") {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(next) = connect(address, b"http/1.1").await {
                        stream = next;
                    }
                }
            }
        }));
    }
    ready.wait().await;

    // A third downloader opening fresh connections must be rotated in and make
    // progress without starving while the 16 busy connections stay active.
    for attempt in 0..5 {
        let mut third = connect(address, b"http/1.1").await.unwrap();
        let reply = ask_full(&mut third, &path, body.len()).await;
        assert!(
            reply.starts_with("HTTP/1.1 200") && reply.ends_with("cover-bytes-for-fairness-check"),
            "third downloader starved on attempt {attempt}: {reply:?}"
        );
    }

    stop.store(true, Ordering::Relaxed);
    for task in busy {
        let _ = task.await;
    }
}
