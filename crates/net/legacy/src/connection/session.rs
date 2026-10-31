use std::time::Duration;

use tape_core::{DeviceId, NodeId, PeerConnectionState};
use tape_protocol::{ControlRequest, ControlResponse, HelloRequest};
use tokio::sync::{mpsc, oneshot};

use super::manager::SnapshotStore;
use crate::{PairedPeer, ReplicationError, TcpJsonTransport};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

pub(super) enum SessionCommand {
    Request {
        request: ControlRequest,
        reply: oneshot::Sender<Result<ControlResponse, ReplicationError>>,
    },
}

pub(super) async fn run_session(
    peer: PairedPeer,
    local_node_id: NodeId,
    device_id: DeviceId,
    mut commands: mpsc::Receiver<SessionCommand>,
    snapshots: std::sync::Arc<SnapshotStore>,
) {
    let mut retry_delay = Duration::from_secs(1);
    loop {
        let _ = snapshots.update(&peer, PeerConnectionState::Connecting, None);
        match connect(&peer, &local_node_id, &device_id).await {
            Ok(transport) => {
                retry_delay = Duration::from_secs(1);
                let _ = snapshots.update(&peer, PeerConnectionState::Available, None);
                match run_connected(
                    &peer,
                    &local_node_id,
                    &device_id,
                    transport,
                    &mut commands,
                    &snapshots,
                )
                .await
                {
                    Some(error) => {
                        let _ = snapshots.update(
                            &peer,
                            PeerConnectionState::Offline,
                            Some(error.message),
                        );
                    }
                    None => return,
                }
            }
            Err(error) => {
                let _ = snapshots.update(&peer, PeerConnectionState::Offline, Some(error.message));
            }
        }

        let sleep = tokio::time::sleep(retry_delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                command = commands.recv() => match command {
                    Some(SessionCommand::Request { reply, .. }) => {
                        let _ = reply.send(Err(ReplicationError::new(format!(
                            "peer {} is offline",
                            peer.node_id.0
                        ))));
                    }
                    None => return,
                }
            }
        }
        retry_delay = (retry_delay * 2).min(MAX_RETRY_DELAY);
    }
}

async fn connect(
    peer: &PairedPeer,
    local_node_id: &NodeId,
    device_id: &DeviceId,
) -> Result<TcpJsonTransport, ReplicationError> {
    let mut transport = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpJsonTransport::connect(peer.replication_address),
    )
    .await
    .map_err(|_| ReplicationError::new("connection timed out"))??;
    let response = tokio::time::timeout(
        HEARTBEAT_TIMEOUT,
        transport.control(ControlRequest::Hello(hello(local_node_id, device_id))),
    )
    .await
    .map_err(|_| ReplicationError::new("peer handshake timed out"))??;
    match response {
        ControlResponse::Hello(response) if response.node_id == peer.node_id => Ok(transport),
        ControlResponse::Hello(response) => Err(ReplicationError::new(format!(
            "peer identity mismatch: expected {}, got {}",
            peer.node_id.0, response.node_id.0
        ))),
        response => Err(ReplicationError::new(format!(
            "unexpected peer handshake response: {response:?}"
        ))),
    }
}

async fn run_connected(
    peer: &PairedPeer,
    local_node_id: &NodeId,
    device_id: &DeviceId,
    mut transport: TcpJsonTransport,
    commands: &mut mpsc::Receiver<SessionCommand>,
    snapshots: &SnapshotStore,
) -> Option<ReplicationError> {
    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    heartbeat.tick().await;

    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(SessionCommand::Request { request, reply }) => {
                    let result = tokio::time::timeout(REQUEST_TIMEOUT, transport.control(request))
                        .await
                        .map_err(|_| ReplicationError::new("peer request timed out"))
                        .and_then(|result| result);
                    match result {
                        Ok(response) => {
                            heartbeat.reset();
                            let _ = snapshots.update(peer, PeerConnectionState::Available, None);
                            let _ = reply.send(Ok(response));
                        }
                        Err(error) => {
                            let _ = reply.send(Err(error.clone()));
                            return Some(error);
                        }
                    }
                }
                None => return None,
            },
            _ = heartbeat.tick() => {
                let result = tokio::time::timeout(
                    HEARTBEAT_TIMEOUT,
                    transport.control(ControlRequest::Hello(hello(local_node_id, device_id))),
                ).await;
                match result {
                    Ok(Ok(ControlResponse::Hello(response))) if response.node_id == peer.node_id => {
                        let _ = snapshots.update(peer, PeerConnectionState::Available, None);
                    }
                    Ok(Ok(response)) => {
                        return Some(ReplicationError::new(format!(
                            "unexpected heartbeat response: {response:?}"
                        )));
                    }
                    Ok(Err(error)) => return Some(error),
                    Err(_) => return Some(ReplicationError::new("peer heartbeat timed out")),
                }
            }
        }
    }
}

fn hello(local_node_id: &NodeId, device_id: &DeviceId) -> HelloRequest {
    HelloRequest {
        device_id: device_id.clone(),
        node_id: local_node_id.clone(),
        current_clock: Default::default(),
    }
}
