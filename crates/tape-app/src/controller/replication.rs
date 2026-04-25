use std::net::SocketAddr;

use tape_replication::{DiscoveredPeer, DiscoveryEvent, PairingCode};

use crate::{
    AllowConnectPhase, AppError, ConnectLibraryPhase, DiscoveredPeerViewModel, PeerId, PeerStatus,
    ReplicationTaskKind, ReplicationTaskState, ReplicationTaskViewModel,
};

use super::{AppController, DirtyViews, ReplicationControllerEvent};

impl AppController {
    pub(crate) async fn start_library_discovery(&mut self) -> Result<(), AppError> {
        eprintln!("[tape-app] starting library discovery");
        self.stop_library_discovery_task();
        let mut discovery = self.replication.discover_peers().await?;
        let events = self.replication_events_tx.clone();
        self.library_discovery_task = Some(tokio::spawn(async move {
            while let Some(event) = discovery.next_event().await {
                if events
                    .send(ReplicationControllerEvent::Discovery(event))
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.state.replication.connect.phase = ConnectLibraryPhase::Scanning;
        self.state.replication.connect.peer = None;
        self.state.replication.connect.message =
            Some("Scanning the local network for a running Tape app...".to_owned());
        self.state.replication.last_error = None;
        self.state
            .replication
            .active_tasks
            .retain(|task| task.kind != ReplicationTaskKind::Discover);
        self.state
            .replication
            .active_tasks
            .push(ReplicationTaskViewModel {
                id: "library-discovery".to_owned(),
                kind: ReplicationTaskKind::Discover,
                state: ReplicationTaskState::Running,
                peer_id: None,
                progress: None,
                message: Some("Scanning local network".to_owned()),
            });
        Ok(())
    }

    pub(crate) fn stop_library_discovery(&mut self) {
        eprintln!("[tape-app] stopping library discovery");
        self.stop_library_discovery_task();
        self.state.replication.connect = Default::default();
        self.state.replication.active_tasks.retain(|task| {
            task.kind != ReplicationTaskKind::Discover
                || task.state != ReplicationTaskState::Running
        });
    }

    pub(crate) fn handle_replication_event(
        &mut self,
        event: ReplicationControllerEvent,
    ) -> DirtyViews {
        match event {
            ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerFound(peer)) => {
                eprintln!(
                    "[tape-app] library discovery found peer {} {} at {}",
                    peer.node_id.0, peer.device_name, peer.address
                );
                self.state.replication.connect.phase = ConnectLibraryPhase::PeerFound;
                self.state.replication.connect.peer = Some(DiscoveredPeerViewModel {
                    node_id: peer.node_id,
                    device_name: peer.device_name,
                    address: peer.address.to_string(),
                });
                self.state.replication.connect.message =
                    Some("A Tape app was found on the local network.".to_owned());
            }
            ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerLost(node_id)) => {
                eprintln!("[tape-app] library discovery lost peer {}", node_id.0);
                if self
                    .state
                    .replication
                    .connect
                    .peer
                    .as_ref()
                    .is_some_and(|peer| peer.node_id == node_id)
                {
                    self.state.replication.connect.phase = ConnectLibraryPhase::Scanning;
                    self.state.replication.connect.peer = None;
                    self.state.replication.connect.message =
                        Some("The discovered Tape app disappeared. Scanning again...".to_owned());
                }
            }
        }

        DirtyViews::replication()
    }

    pub(crate) async fn submit_pairing_code(&mut self, code: String) -> Result<(), AppError> {
        if !is_pairing_code_valid(&code, self.state.replication.connect.code_len) {
            self.fail_connect_library("The key must contain 6 uppercase alphanumeric characters.");
            return Ok(());
        }

        let Some(peer) = self.state.replication.connect.peer.clone() else {
            self.fail_connect_library("No Tape app has been discovered yet.");
            return Ok(());
        };

        let address = peer.address.parse::<SocketAddr>().map_err(|error| {
            AppError::new(format!("discovered peer has an invalid address: {error}"))
        })?;
        self.state.replication.connect.phase = ConnectLibraryPhase::Pairing;
        self.state.replication.connect.message = Some("Sending pairing key...".to_owned());
        eprintln!(
            "[tape-app] submitting pairing code to peer {} at {}",
            peer.node_id.0, address
        );

        let paired_peer = self
            .replication
            .submit_pairing_code(
                DiscoveredPeer {
                    node_id: peer.node_id,
                    device_name: peer.device_name,
                    address,
                },
                PairingCode(code),
            )
            .await;

        match paired_peer {
            Ok(peer) => {
                eprintln!(
                    "[tape-app] pairing accepted by peer {} {} at {}",
                    peer.node_id.0, peer.device_name, peer.address
                );
                self.stop_library_discovery_task();
                self.state.replication.active_tasks.retain(|task| {
                    task.kind != ReplicationTaskKind::Discover
                        || task.state != ReplicationTaskState::Running
                });
                self.state.replication.connect.phase = ConnectLibraryPhase::Connected;
                self.state.replication.connect.message =
                    Some("Pairing accepted. Metadata sync is not wired yet.".to_owned());
                self.state.replication.last_error = None;
            }
            Err(error) => {
                eprintln!("[tape-app] pairing failed: {}", error.message);
                self.fail_connect_library(error.message);
            }
        }

        Ok(())
    }

    pub(crate) fn cancel_pairing_server(&mut self) {
        self.state.replication.allow_connect = Default::default();
    }

    pub(crate) async fn start_pairing_server(&mut self) -> Result<(), AppError> {
        eprintln!("[tape-app] starting pairing server");
        self.state.replication.allow_connect.phase = AllowConnectPhase::Advertising;
        self.state.replication.allow_connect.message =
            Some("Preparing this library for pairing...".to_owned());

        match self.replication.start_pairing_server().await {
            Ok(session) => {
                eprintln!(
                    "[tape-app] pairing server ready, code={} expires_at={:?}",
                    session.code.0, session.expires_at_unix_ms
                );
                self.state.replication.allow_connect.phase = AllowConnectPhase::AwaitingCode;
                self.state.replication.allow_connect.code = Some(session.code.0);
                self.state.replication.allow_connect.expires_at_unix_ms =
                    Some(session.expires_at_unix_ms);
                self.state.replication.allow_connect.message =
                    Some("Share this code with the new device.".to_owned());
                self.state.replication.last_error = None;
            }
            Err(error) => {
                eprintln!("[tape-app] pairing server failed: {}", error.message);
                self.state.replication.allow_connect.phase = AllowConnectPhase::Failed;
                self.state.replication.allow_connect.message = Some(error.message.clone());
                self.state.replication.last_error = Some(error.message);
            }
        }

        Ok(())
    }

    pub(crate) fn fail_replication(&mut self, message: impl Into<String>) {
        self.fail_replication_for_peer(None, message);
    }

    pub(crate) fn fail_replication_for_peer(
        &mut self,
        peer_id: Option<PeerId>,
        message: impl Into<String>,
    ) {
        let message = message.into();
        if let Some(peer_id) = peer_id.as_ref() {
            if let Some(peer) = self
                .state
                .replication
                .peers
                .iter_mut()
                .find(|peer| &peer.peer_id == peer_id)
            {
                peer.status = PeerStatus::Error;
                peer.last_error = Some(message.clone());
            }
        }
        self.state.replication.last_error = Some(message);
    }

    fn fail_connect_library(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.state.replication.connect.phase = ConnectLibraryPhase::Failed;
        self.state.replication.connect.message = Some(message.clone());
        self.state.replication.last_error = Some(message);
    }

    fn stop_library_discovery_task(&mut self) {
        if let Some(task) = self.library_discovery_task.take() {
            task.abort();
        }
    }
}

fn is_pairing_code_valid(code: &str, expected_len: usize) -> bool {
    code.len() == expected_len
        && code
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
}
