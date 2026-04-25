use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tape_core::{DeviceId, NodeId};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::{PairedPeer, PairingCode, PairingSession, ReplicationError};

const PAIRING_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const DEFAULT_PAIRING_TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone)]
pub struct PairingIdentity {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
}

#[derive(Debug)]
pub struct PairingServer {
    pub session: PairingSession,
    pub address: SocketAddr,
    task: JoinHandle<()>,
}

impl PairingServer {
    pub async fn start(identity: PairingIdentity) -> Result<Self, ReplicationError> {
        let listener = TcpListener::bind("0.0.0.0:0")
            .await
            .map_err(pairing_io_error)?;
        let address = listener.local_addr().map_err(pairing_io_error)?;
        let session = PairingSession {
            code: PairingCode(generate_pairing_code()),
            expires_at_unix_ms: unix_time_ms() + DEFAULT_PAIRING_TTL.as_millis() as i64,
        };
        let server = PairingAcceptor {
            identity: Arc::new(identity),
            session: session.clone(),
        };
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, remote_address)) = listener.accept().await else {
                    break;
                };
                let server = server.clone();
                tokio::spawn(async move {
                    let _ = server.handle_connection(stream, remote_address).await;
                });
            }
        });

        Ok(Self {
            session,
            address,
            task,
        })
    }
}

impl Drop for PairingServer {
    fn drop(&mut self) {
        self.task.abort();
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
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .await
            .map_err(pairing_io_error)?;
        if bytes == 0 {
            return Ok(());
        }

        let request = serde_json::from_str::<PairingRequest>(line.trim_end())
            .map_err(|error| ReplicationError::new(format!("invalid pairing request: {error}")))?;
        let response = self.handle_request(request, remote_address);
        let encoded = serde_json::to_string(&response)
            .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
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
    ) -> PairingResponse {
        if unix_time_ms() > self.session.expires_at_unix_ms {
            return PairingResponse::Rejected {
                message: "pairing code expired".to_owned(),
            };
        }

        if request.code != self.session.code.0 {
            return PairingResponse::Rejected {
                message: "invalid pairing code".to_owned(),
            };
        }

        let peer = PairedPeerPayload {
            node_id: self.identity.node_id.0.clone(),
            device_id: self.identity.device_id.0.clone(),
            device_name: self.identity.device_name.clone(),
            address: remote_address.to_string(),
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
    address: String,
}

pub async fn submit_pairing_code(
    peer: crate::DiscoveredPeer,
    code: PairingCode,
    identity: PairingIdentity,
) -> Result<PairedPeer, ReplicationError> {
    let peer_address = peer.address;
    let mut stream = TcpStream::connect(peer_address)
        .await
        .map_err(pairing_io_error)?;
    let request = PairingRequest {
        code: code.0,
        node_id: identity.node_id.0,
        device_id: identity.device_id.0,
        device_name: identity.device_name,
    };
    let encoded = serde_json::to_string(&request)
        .map_err(|error| ReplicationError::new(format!("serde error: {error}")))?;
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

    match serde_json::from_str::<PairingResponse>(line.trim_end())
        .map_err(|error| ReplicationError::new(format!("invalid pairing response: {error}")))?
    {
        PairingResponse::Accepted { peer } => Ok(PairedPeer {
            node_id: NodeId(peer.node_id),
            device_id: DeviceId(peer.device_id),
            device_name: peer.device_name,
            address: peer_address,
        }),
        PairingResponse::Rejected { message } => Err(ReplicationError::new(message)),
    }
}

fn generate_pairing_code() -> String {
    let mut value = rand::random::<u64>();
    let mut code = String::with_capacity(6);
    for _ in 0..6 {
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
