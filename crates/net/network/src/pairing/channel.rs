//! Code-authenticated TLS for one rendezvous. No device identities or library
//! credentials cross this boundary. The caller owns the invitation lifetime.
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

use super::{PairingError, authenticate_client, authenticate_server};
use crate::{PeerId, tls};

const ALPN: &[u8] = b"tape-rendezvous/1";

pub struct Channel {
    pub stream: TlsStream<TcpStream>,
    pub local: PeerId,
    pub remote: PeerId,
}

impl Channel {
    fn new(stream: TlsStream<TcpStream>, exporter: [u8; 32]) -> Self {
        // Session-scoped peer names. Never expose the TLS exporter itself.
        let id = blake3::hash(&exporter).to_hex();
        let host = PeerId(format!("host-{id}"));
        let guest = PeerId(format!("guest-{id}"));
        let (local, remote) = match &stream {
            TlsStream::Server(_) => (host, guest),
            TlsStream::Client(_) => (guest, host),
        };
        Self {
            stream,
            local,
            remote,
        }
    }
}

fn protocol(error: impl std::fmt::Display) -> PairingError {
    PairingError::Protocol(error.to_string())
}

pub async fn connect_channel(tcp: TcpStream, password: &str) -> Result<Channel, PairingError> {
    tcp.set_nodelay(true).map_err(protocol)?;
    let config = tls::client_config(ALPN).map_err(protocol)?;
    let mut stream = TlsConnector::from(Arc::new(config))
        .connect(tls::server_name(), tcp)
        .await
        .map_err(protocol)?;
    let exporter = authenticate_client(&mut stream, ALPN, password).await?;
    Ok(Channel::new(stream.into(), exporter))
}

/// Reserve a guess when a complete proof is ready to check. Claim the
/// invitation before confirming success, even if several proofs were valid.
pub async fn accept_channel(
    tcp: TcpStream,
    password: &str,
    reserve: impl FnOnce() -> bool,
    claim: impl FnOnce() -> bool,
) -> Result<Channel, PairingError> {
    tcp.set_nodelay(true).map_err(protocol)?;
    let mut config = tls::server_config().map_err(protocol)?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    let mut stream = TlsAcceptor::from(Arc::new(config))
        .accept(tcp)
        .await
        .map_err(protocol)?;
    if stream.get_ref().1.alpn_protocol() != Some(ALPN) {
        return Err(PairingError::WrongCode);
    }
    let (exporter, ()) =
        authenticate_server(&mut stream, password, reserve, || claim().then_some(())).await?;
    Ok(Channel::new(stream.into(), exporter))
}
