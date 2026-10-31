use std::sync::{Arc, Mutex};

use crate::runtime::RuntimeNode;
use crate::{
    AppError, CommandSender, CommandView, PeerStatus, PeerViewModel, ReplicationTaskViewModel,
    ReplicationViewModel, SetupCommand, StatusViewModel, ViewNode,
};
use tape_core::{DeviceId, NodeId};
use tape_replication::{
    DiscoveredPeer, DiscoveredPeerService, DiscoveryEvent, PairingCode, ReplicationManager,
};
use tokio::sync::watch;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct SetupView {
    pub device_name: String,
    pub device_id: String,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
}

#[derive(Clone)]
pub(crate) struct SetupState {
    device_name: String,
    device_id: String,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
    // this uses a Vec and not a BTreeMap because size for this data is typically <<100
    discovered_libraries: Arc<Mutex<Vec<DiscoveredPeer>>>,
    discovery_subscription: Arc<Mutex<Option<SetupDiscoverySubscription>>>,
}

struct SetupDiscoverySubscription {
    cancel: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl SetupState {
    pub(crate) fn new(device_name: impl Into<String>, device_id: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            device_id: device_id.into(),
            status: RuntimeNode::named("setup.status", StatusViewModel::default()),
            replication: RuntimeNode::named("setup.replication", ReplicationViewModel::default()),
            discovered_libraries: Arc::new(Mutex::new(Vec::new())),
            discovery_subscription: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn to_view(&self) -> SetupView {
        SetupView {
            device_name: self.device_name.clone(),
            device_id: self.device_id.clone(),
            status: self.status.view_node(),
            replication: self.replication.view_node(),
        }
    }

    pub(crate) fn to_command_view(
        &self,
        commands: CommandSender<SetupCommand>,
    ) -> CommandView<SetupCommand, SetupView> {
        CommandView {
            commands,
            views: self.to_view(),
        }
    }

    /// Stop the work owned by this session (library discovery). Called when
    /// the app transitions away from setup.
    pub(crate) fn shutdown(&self) {
        if let Err(error) = self.stop_library_discovery_subscription() {
            eprintln!(
                "[tape-app] failed to stop setup discovery: {}",
                error.message
            );
        }
    }

    pub(crate) fn publish_status(&self, status: StatusViewModel) {
        self.status.publish(status);
    }

    pub(crate) fn publish_last_error(&self, message: impl Into<String>) {
        let message = message.into();
        self.status
            .update(|status| status.last_error = Some(message));
    }

    pub(crate) fn publish_replication_task(
        &self,
        label: impl Into<String>,
        progress: Option<crate::ProgressViewModel>,
    ) {
        let task = ReplicationTaskViewModel {
            label: label.into(),
            progress,
        };
        self.replication.update(|replication| {
            replication.tasks = vec![task];
            replication.last_error = None;
        });
    }

    pub(crate) fn publish_replication_error(&self, message: impl Into<String>) {
        let message = message.into();
        self.replication.update(|replication| {
            replication.tasks.clear();
            replication.last_error = Some(message);
        });
    }

    pub(crate) fn start_library_discovery_subscription(&self) -> Result<(), AppError> {
        {
            let subscription = self
                .discovery_subscription
                .lock()
                .map_err(|_| AppError::new("setup discovery subscription is unavailable"))?;
            if subscription.is_some() {
                eprintln!("[tape-app] setup discovery subscription already running");
                self.publish_discovery_view(true, None);
                return Ok(());
            }
        }

        self.clear_discovered_libraries()?;
        self.publish_discovery_view(true, None);

        let state = self.clone();
        let device_id = self.device_id.clone();
        let device_name = self.device_name.clone();
        let local_node_id = NodeId(format!("node:{device_id}"));
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let task = tokio::spawn(async move {
            eprintln!("[tape-app] setup discovery task starting");
            state
                .run_library_discovery_subscription(
                    local_node_id,
                    DeviceId(device_id),
                    device_name,
                    cancel_rx,
                )
                .await;
        });

        let mut subscription = self
            .discovery_subscription
            .lock()
            .map_err(|_| AppError::new("setup discovery subscription is unavailable"))?;
        *subscription = Some(SetupDiscoverySubscription {
            cancel: cancel_tx,
            task,
        });
        Ok(())
    }

    pub(crate) fn stop_library_discovery_subscription(&self) -> Result<(), AppError> {
        let previous = self
            .discovery_subscription
            .lock()
            .map_err(|_| AppError::new("setup discovery subscription is unavailable"))?
            .take();
        if let Some(subscription) = previous {
            eprintln!("[tape-app] setup discovery subscription stopping");
            let _ = subscription.cancel.send(true);
            subscription.task.abort();
        }
        self.clear_discovered_libraries()?;
        self.replication.update(|replication| {
            replication.is_discovering = false;
            replication.peers.clear();
            replication.last_error = None;
        });
        Ok(())
    }

    fn clear_discovered_libraries(&self) -> Result<(), AppError> {
        self.discovered_libraries
            .lock()
            .map_err(|_| AppError::new("setup discovered libraries are unavailable"))?
            .clear();
        Ok(())
    }

    pub(crate) fn validated_pairing_code(&self, input: String) -> Result<PairingCode, AppError> {
        PairingCode::parse(input).map_err(|error| AppError::new(error.message))
    }

    pub(crate) fn discovered_library(&self, peer_id: &str) -> Result<DiscoveredPeer, AppError> {
        self.discovered_libraries
            .lock()
            .map_err(|_| AppError::new("setup discovered libraries are unavailable"))?
            .iter()
            .find(|peer| peer.node_id.0 == peer_id)
            .cloned()
            .ok_or_else(|| AppError::new("library is no longer available"))
    }

    fn upsert_discovered_library(&self, peer: DiscoveredPeer) -> Result<(), AppError> {
        let mut peers = self
            .discovered_libraries
            .lock()
            .map_err(|_| AppError::new("setup discovered libraries are unavailable"))?;
        if let Some(existing) = peers
            .iter_mut()
            .find(|existing| existing.node_id == peer.node_id)
        {
            *existing = peer;
        } else {
            peers.push(peer);
        }
        Ok(())
    }

    fn remove_discovered_library(&self, node_id: &NodeId) -> Result<(), AppError> {
        self.discovered_libraries
            .lock()
            .map_err(|_| AppError::new("setup discovered libraries are unavailable"))?
            .retain(|peer| peer.node_id != *node_id);
        Ok(())
    }

    /// Publish the discovery fields of the replication view.
    ///
    /// The discovered-library lock is held while publishing so that two
    /// concurrent publishers (the discovery task and a command handler) cannot
    /// publish their peer snapshots out of order. Only discovery-owned fields
    /// are touched; pairing tasks published concurrently are preserved.
    fn publish_discovery_view(&self, is_discovering: bool, last_error: Option<String>) {
        let discovered = self.discovered_libraries.lock();
        let peers = discovered
            .as_ref()
            .map(|peers| {
                peers
                    .iter()
                    .map(|peer| PeerViewModel {
                        id: peer.node_id.0.clone(),
                        name: discovered_library_name(peer),
                        status: PeerStatus::Available,
                    })
                    .collect()
            })
            .unwrap_or_default();

        self.replication.update(|replication| {
            replication.is_discovering = is_discovering;
            replication.peers = peers;
            replication.last_error = last_error;
        });
        drop(discovered);
    }

    async fn run_library_discovery_subscription(
        self,
        local_node_id: NodeId,
        device_id: DeviceId,
        device_name: String,
        mut cancel_rx: watch::Receiver<bool>,
    ) {
        eprintln!("[tape-app] setup discovery starting");
        let manager = match ReplicationManager::with_identity(
            local_node_id.clone(),
            device_id,
            device_name,
        ) {
            Ok(manager) => manager,
            Err(error) => {
                self.publish_discovery_view(false, Some(error.message));
                return;
            }
        };

        let mut discovery = match manager.discover_peers().await {
            Ok(discovery) => discovery,
            Err(error) => {
                self.publish_discovery_view(false, Some(error.message));
                return;
            }
        };

        loop {
            tokio::select! {
                changed = cancel_rx.changed() => {
                    if changed.is_err() || *cancel_rx.borrow() {
                        eprintln!("[tape-app] setup discovery cancelled");
                        break;
                    }
                }
                event = discovery.next_event() => {
                    let Some(event) = event else {
                        eprintln!("[tape-app] setup discovery event stream closed");
                        break;
                    };
                    match event {
                        DiscoveryEvent::PeerFound(peer) => {
                            if peer.service == DiscoveredPeerService::Pairing && peer.library.is_some() {
                                eprintln!(
                                    "[tape-app] setup discovery found library node={} device={} address={} library={}",
                                    peer.node_id.0,
                                    peer.device_name,
                                    peer.address,
                                    peer.library.as_ref().map(|library| library.name.as_str()).unwrap_or("")
                                );
                                if let Err(error) = self.upsert_discovered_library(peer) {
                                    self.publish_discovery_view(true, Some(error.message));
                                } else {
                                    self.publish_discovery_view(true, None);
                                }
                            } else {
                                eprintln!(
                                    "[tape-app] setup discovery ignored peer node={} device={} service={:?} has_library={}",
                                    peer.node_id.0,
                                    peer.device_name,
                                    peer.service,
                                    peer.library.is_some()
                                );
                            }
                        }
                        DiscoveryEvent::PeerLost(node_id) => {
                            eprintln!("[tape-app] setup discovery lost library node={}", node_id.0);
                            if let Err(error) = self.remove_discovered_library(&node_id) {
                                self.publish_discovery_view(true, Some(error.message));
                            } else {
                                self.publish_discovery_view(true, None);
                            }
                        }
                    }
                }
            }
        }

        self.publish_discovery_view(false, None);
        eprintln!("[tape-app] setup discovery stopped");
    }
}

fn discovered_library_name(peer: &DiscoveredPeer) -> String {
    peer.library
        .as_ref()
        .map(|library| format!("{} ({})", library.name, peer.device_name))
        .unwrap_or_else(|| peer.device_name.clone())
}
