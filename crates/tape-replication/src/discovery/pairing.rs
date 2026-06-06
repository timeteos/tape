use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tape_core::{DeviceId, NodeId};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::{
    AdvertisedLibrary, PairedPeer, PairingCode, PairingSession, ReplicationError,
    discovery::types::PAIRING_CODE_LEN,
};

const PAIRING_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const DEFAULT_PAIRING_TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone)]
pub struct PairingIdentity {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub replication_port: u16,
    pub library: Option<AdvertisedLibrary>,
}

#[derive(Debug)]
pub struct PairingServer {
    pub session: PairingSession,
    pub address: SocketAddr,
    tasks: Vec<JoinHandle<()>>,
}

impl PairingServer {
    pub async fn start(identity: PairingIdentity) -> Result<Self, ReplicationError> {
        let bound = bind_pairing_listeners().await?;
        let session = PairingSession {
            code: PairingCode(generate_pairing_code()),
            expires_at_unix_ms: unix_time_ms() + DEFAULT_PAIRING_TTL.as_millis() as i64,
        };
        let server = PairingAcceptor {
            identity: Arc::new(identity),
            session: session.clone(),
        };
        let tasks = bound
            .listeners
            .into_iter()
            .map(|listener| spawn_accept_loop(listener, server.clone()))
            .collect();

        eprintln!(
            "[tape-replication] pairing server listening on port {} (ipv4={}, ipv6={})",
            bound.port, bound.ipv4, bound.ipv6
        );

        Ok(Self {
            session,
            address: bound.loopback_address,
            tasks,
        })
    }
}

impl Drop for PairingServer {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

#[derive(Clone)]
struct PairingAcceptor {
    identity: Arc<PairingIdentity>,
    session: PairingSession,
}

impl PairingAcceptor {
    async fn handle_connection(
        &self,
        stream: TcpStream,
        remote_address: SocketAddr,
    ) -> Result<(), ReplicationError> {
        let local_address = stream.local_addr().map_err(pairing_io_error)?;
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .await
            .map_err(pairing_io_error)?;
        if bytes == 0 {
            eprintln!(
                "[tape-replication] pairing connection from {remote_address} closed before request bytes were received"
            );
            return Ok(());
        }

        let raw_request = line.trim_end();
        eprintln!(
            "[tape-replication] raw pairing request from {remote_address} to {local_address}: {raw_request}"
        );
        let request = serde_json::from_str::<PairingRequest>(raw_request).map_err(|error| {
            ReplicationError::new(format!(
                "invalid pairing request: {error}; payload={raw_request}"
            ))
        })?;
        eprintln!(
            "[tape-replication] pairing request from {remote_address} node={} device={} device_name={}",
            request.node_id, request.device_id, request.device_name
        );
        let response = self.handle_request(request, remote_address, local_address);
        let encoded = serde_json::to_string(&response)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
        eprintln!("[tape-replication] raw pairing response to {remote_address}: {encoded}");
        write_half
            .write_all(encoded.as_bytes())
            .await
            .map_err(pairing_io_error)?;
        write_half
            .write_all(b"\n")
            .await
            .map_err(pairing_io_error)?;
        write_half.flush().await.map_err(pairing_io_error)
    }

    fn handle_request(
        &self,
        request: PairingRequest,
        remote_address: SocketAddr,
        local_address: SocketAddr,
    ) -> PairingResponse {
        if unix_time_ms() > self.session.expires_at_unix_ms {
            eprintln!("[tape-replication] pairing rejected for {remote_address}: code expired");
            return PairingResponse::Rejected {
                message: "pairing code expired".to_owned(),
            };
        }

        if request.code != self.session.code.0 {
            eprintln!("[tape-replication] pairing rejected for {remote_address}: invalid code");
            return PairingResponse::Rejected {
                message: "invalid pairing code".to_owned(),
            };
        }

        eprintln!("[tape-replication] pairing accepted for {remote_address}");
        let peer = PairedPeerPayload {
            node_id: self.identity.node_id.0.clone(),
            device_id: self.identity.device_id.0.clone(),
            device_name: self.identity.device_name.clone(),
            replication_address: SocketAddr::new(
                local_address.ip(),
                self.identity.replication_port,
            )
            .to_string(),
            library: self
                .identity
                .library
                .as_ref()
                .map(PairedLibraryPayload::from),
        };

        PairingResponse::Accepted { peer }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PairingRequest {
    code: String,
    node_id: String,
    device_id: String,
    device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PairingResponse {
    Accepted { peer: PairedPeerPayload },
    Rejected { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PairedPeerPayload {
    node_id: String,
    device_id: String,
    device_name: String,
    replication_address: String,
    library: Option<PairedLibraryPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PairedLibraryPayload {
    library_id: String,
    name: String,
    origin_node_id: String,
    created_at_unix_ms: Option<i64>,
    database_size_bytes: u64,
}

impl From<&AdvertisedLibrary> for PairedLibraryPayload {
    fn from(value: &AdvertisedLibrary) -> Self {
        Self {
            library_id: value.library_id.clone(),
            name: value.name.clone(),
            origin_node_id: value.origin_node_id.0.clone(),
            created_at_unix_ms: value.created_at_unix_ms,
            database_size_bytes: value.database_size_bytes,
        }
    }
}

impl From<PairedLibraryPayload> for AdvertisedLibrary {
    fn from(value: PairedLibraryPayload) -> Self {
        Self {
            library_id: value.library_id,
            name: value.name,
            origin_node_id: NodeId(value.origin_node_id),
            created_at_unix_ms: value.created_at_unix_ms,
            database_size_bytes: value.database_size_bytes,
        }
    }
}

pub async fn submit_pairing_code(
    peer: crate::DiscoveredPeer,
    code: PairingCode,
    identity: PairingIdentity,
) -> Result<PairedPeer, ReplicationError> {
    let peer_address = peer.address;
    eprintln!(
        "[tape-replication] submitting pairing code to {} ({})",
        peer.device_name, peer_address
    );
    let mut stream = TcpStream::connect(peer_address).await.map_err(|error| {
        ReplicationError::new(format!("pairing connect to {peer_address} failed: {error}"))
    })?;
    let request = PairingRequest {
        code: code.0,
        node_id: identity.node_id.0,
        device_id: identity.device_id.0,
        device_name: identity.device_name,
    };
    let encoded = serde_json::to_string(&request)
        .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
    eprintln!("[tape-replication] raw outgoing pairing request to {peer_address}: {encoded}");
    stream
        .write_all(encoded.as_bytes())
        .await
        .map_err(pairing_io_error)?;
    stream.write_all(b"\n").await.map_err(pairing_io_error)?;
    stream.flush().await.map_err(pairing_io_error)?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let bytes = reader
        .read_line(&mut line)
        .await
        .map_err(pairing_io_error)?;
    if bytes == 0 {
        return Err(ReplicationError::new(
            "peer closed the pairing connection before responding",
        ));
    }

    let raw_response = line.trim_end();
    eprintln!(
        "[tape-replication] raw incoming pairing response from {peer_address}: {raw_response}"
    );

    match serde_json::from_str::<PairingResponse>(raw_response).map_err(|error| {
        ReplicationError::new(format!(
            "invalid pairing response: {error}; payload={raw_response}"
        ))
    })? {
        PairingResponse::Accepted { peer } => Ok(PairedPeer {
            node_id: NodeId(peer.node_id),
            device_id: DeviceId(peer.device_id),
            device_name: peer.device_name,
            pairing_address: peer_address,
            replication_address: peer.replication_address.parse().map_err(|error| {
                ReplicationError::new(format!(
                    "invalid replication address in pairing response: {error}"
                ))
            })?,
            library: peer.library.map(AdvertisedLibrary::from),
        }),
        PairingResponse::Rejected { message } => Err(ReplicationError::new(message)),
    }
}

fn generate_pairing_code() -> String {
    let mut value = rand::random::<u64>();
    let mut code = String::with_capacity(PAIRING_CODE_LEN);
    for _ in 0..PAIRING_CODE_LEN {
        let index = (value as usize) % PAIRING_CODE_ALPHABET.len();
        code.push(PAIRING_CODE_ALPHABET[index] as char);
        value /= PAIRING_CODE_ALPHABET.len() as u64;
    }
    code
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn pairing_io_error(error: std::io::Error) -> ReplicationError {
    ReplicationError::new(format!("pairing io error: {error}"))
}

struct BoundPairingListeners {
    listeners: Vec<TcpListener>,
    port: u16,
    ipv4: bool,
    ipv6: bool,
    loopback_address: SocketAddr,
}

async fn bind_pairing_listeners() -> Result<BoundPairingListeners, ReplicationError> {
    let mut listeners = Vec::new();
    let mut ipv4 = false;
    let mut ipv6 = false;

    match TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))).await {
        Ok(listener) => {
            let port = listener.local_addr().map_err(pairing_io_error)?.port();
            listeners.push(listener);
            ipv6 = true;

            match TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await {
                Ok(listener) => {
                    listeners.push(listener);
                    ipv4 = true;
                }
                Err(error) if error.kind() == ErrorKind::AddrInUse => {
                    // On dual-stack platforms the IPv6 wildcard listener also
                    // accepts IPv4-mapped connections, so the IPv4 bind can be
                    // legitimately unavailable.
                    ipv4 = true;
                }
                Err(error) => {
                    eprintln!(
                        "[tape-replication] pairing IPv4 listener unavailable on port {port}: {error}"
                    );
                }
            }

            return Ok(BoundPairingListeners {
                listeners,
                port,
                ipv4,
                ipv6,
                loopback_address: SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
            });
        }
        Err(error) => {
            eprintln!("[tape-replication] pairing IPv6 listener unavailable: {error}");
        }
    }

    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
        .await
        .map_err(pairing_io_error)?;
    let port = listener.local_addr().map_err(pairing_io_error)?.port();
    listeners.push(listener);
    ipv4 = true;

    Ok(BoundPairingListeners {
        listeners,
        port,
        ipv4,
        ipv6,
        loopback_address: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
    })
}

fn spawn_accept_loop(listener: TcpListener, server: PairingAcceptor) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((stream, remote_address)) = listener.accept().await else {
                break;
            };
            let server = server.clone();
            tokio::spawn(async move {
                if let Err(error) = server.handle_connection(stream, remote_address).await {
                    eprintln!("[tape-replication] pairing connection error: {error}");
                }
            });
        }
    })
}
