use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tape_core::NodeId;
use tokio::sync::mpsc;

use crate::discovery::TAPE_SERVICE_TYPE;
use crate::discovery::pairing::PairingIdentity;
use crate::{DiscoveredPeer, Discovery, DiscoveryEvent, ReplicationError};

const TXT_NODE_ID: &str = "node_id";
const TXT_DEVICE_ID: &str = "device_id";
const TXT_DEVICE_NAME: &str = "device_name";
const TXT_PAIRING: &str = "pairing";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsDiscoveryConfig {
    pub service_type: String,
    pub mdns_port: Option<u16>,
}

impl Default for MdnsDiscoveryConfig {
    fn default() -> Self {
        Self {
            service_type: TAPE_SERVICE_TYPE.to_owned(),
            mdns_port: None,
        }
    }
}

#[derive(Clone)]
pub struct MdnsDiscovery {
    daemon: Arc<ServiceDaemon>,
    config: MdnsDiscoveryConfig,
}

impl MdnsDiscovery {
    pub fn new(config: MdnsDiscoveryConfig) -> Result<Self, ReplicationError> {
        let daemon = match config.mdns_port {
            Some(port) => ServiceDaemon::new_with_port(port),
            None => ServiceDaemon::new(),
        }
        .map_err(mdns_error)?;

        Ok(Self {
            daemon: Arc::new(daemon),
            config,
        })
    }

    pub fn browse(&self, local_node_id: NodeId) -> Result<Discovery, ReplicationError> {
        let receiver = self
            .daemon
            .browse(&self.config.service_type)
            .map_err(mdns_error)?;
        let (tx, rx) = mpsc::unbounded_channel();
        let service_type = self.config.service_type.clone();
        let daemon = self.daemon.clone();
        let task = tokio::spawn(async move {
            let mut seen = HashMap::<String, NodeId>::new();
            while let Ok(event) = receiver.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(service) => {
                        let fullname = service.get_fullname().to_owned();
                        if let Some(peer) = discovered_peer_from_service(&service) {
                            if peer.node_id != local_node_id {
                                seen.insert(fullname, peer.node_id.clone());
                                let _ = tx.send(DiscoveryEvent::PeerFound(peer));
                            }
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        if let Some(node_id) = seen.remove(&fullname) {
                            let _ = tx.send(DiscoveryEvent::PeerLost(node_id));
                        }
                    }
                    ServiceEvent::SearchStopped(_) => break,
                    _ => {}
                }
            }
            let _ = daemon.stop_browse(&service_type);
        });

        Ok(Discovery { events: rx, task })
    }

    pub fn advertise_pairing(
        &self,
        identity: &PairingIdentity,
        port: u16,
    ) -> Result<MdnsAdvertisement, ReplicationError> {
        let instance_name = service_instance_name(&identity.node_id);
        let host_name = format!("{}.local.", sanitize_label(&instance_name));
        let properties = [
            (TXT_NODE_ID, identity.node_id.0.as_str()),
            (TXT_DEVICE_ID, identity.device_id.0.as_str()),
            (TXT_DEVICE_NAME, identity.device_name.as_str()),
            (TXT_PAIRING, "1"),
        ];
        let service_info = ServiceInfo::new(
            &self.config.service_type,
            &instance_name,
            &host_name,
            (),
            port,
            &properties[..],
        )
        .map_err(mdns_error)?
        .enable_addr_auto();
        let fullname = service_info.get_fullname().to_owned();
        self.daemon.register(service_info).map_err(mdns_error)?;

        Ok(MdnsAdvertisement {
            daemon: self.daemon.clone(),
            fullname,
        })
    }
}

pub struct MdnsAdvertisement {
    daemon: Arc<ServiceDaemon>,
    fullname: String,
}

impl Drop for MdnsAdvertisement {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
    }
}

fn discovered_peer_from_service(service: &mdns_sd::ResolvedService) -> Option<DiscoveredPeer> {
    if service.get_property_val_str(TXT_PAIRING) != Some("1") {
        return None;
    }

    let node_id = service.get_property_val_str(TXT_NODE_ID)?;
    let device_name = service
        .get_property_val_str(TXT_DEVICE_NAME)
        .unwrap_or("Tape")
        .to_owned();
    let address = first_reachable_address(service.get_addresses(), service.get_port())?;

    Some(DiscoveredPeer {
        node_id: NodeId(node_id.to_owned()),
        device_name,
        address,
    })
}

fn first_reachable_address(
    addresses: &HashSet<mdns_sd::ScopedIp>,
    port: u16,
) -> Option<SocketAddr> {
    addresses
        .iter()
        .map(mdns_sd::ScopedIp::to_ip_addr)
        .find(|address| !address.is_loopback() && !address.is_unspecified())
        .or_else(|| addresses.iter().map(mdns_sd::ScopedIp::to_ip_addr).next())
        .map(|address| SocketAddr::new(address, port))
}

fn service_instance_name(node_id: &NodeId) -> String {
    let suffix = node_id.0.chars().take(8).collect::<String>();
    sanitize_label(&format!("Tape-{suffix}"))
}

fn sanitize_label(value: &str) -> String {
    let label = value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect::<String>();
    if label.is_empty() {
        "Tape".to_owned()
    } else {
        label
    }
}

fn mdns_error(error: mdns_sd::Error) -> ReplicationError {
    ReplicationError::new(format!("mDNS error: {error}"))
}
