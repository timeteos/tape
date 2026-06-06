use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tape_core::NodeId;
use tokio::sync::mpsc;

use crate::discovery::TAPE_SERVICE_TYPE;
use crate::discovery::pairing::PairingIdentity;
use crate::{
    AdvertisedLibrary, DiscoveredPeer, DiscoveredPeerService, Discovery, DiscoveryEvent,
    ReplicationError,
};

const TXT_NODE_ID: &str = "node_id";
const TXT_DEVICE_ID: &str = "device_id";
const TXT_DEVICE_NAME: &str = "device_name";
const TXT_PAIRING: &str = "pairing";
const TXT_REPLICATION: &str = "replication";
const TXT_LIBRARY_ID: &str = "library_id";
const TXT_LIBRARY_NAME: &str = "library_name";
const TXT_LIBRARY_ORIGIN_NODE_ID: &str = "library_origin_node_id";
const TXT_LIBRARY_CREATED_AT_UNIX_MS: &str = "library_created_at_unix_ms";
const TXT_LIBRARY_DATABASE_SIZE_BYTES: &str = "library_database_size_bytes";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsDiscoveryConfig {
    pub enabled: bool,
    pub service_type: String,
    pub mdns_port: Option<u16>,
}

impl Default for MdnsDiscoveryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            service_type: TAPE_SERVICE_TYPE.to_owned(),
            mdns_port: None,
        }
    }
}

#[derive(Clone)]
pub struct MdnsDiscovery {
    daemon: Option<Arc<ServiceDaemon>>,
    config: MdnsDiscoveryConfig,
}

impl MdnsDiscovery {
    pub fn new(config: MdnsDiscoveryConfig) -> Result<Self, ReplicationError> {
        if !config.enabled {
            return Ok(Self {
                daemon: None,
                config,
            });
        }

        let daemon = match config.mdns_port {
            Some(port) => ServiceDaemon::new_with_port(port),
            None => ServiceDaemon::new(),
        }
        .map_err(mdns_error)?;

        Ok(Self {
            daemon: Some(Arc::new(daemon)),
            config,
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.daemon.is_some()
    }

    pub fn browse(&self, local_node_id: NodeId) -> Result<Discovery, ReplicationError> {
        let Some(daemon) = self.daemon.clone() else {
            let (_tx, rx) = mpsc::unbounded_channel();
            let task = tokio::spawn(async {});
            return Ok(Discovery { events: rx, task });
        };

        eprintln!(
            "[tape-replication] browsing mDNS service {}",
            self.config.service_type
        );
        let receiver = self
            .daemon
            .as_ref()
            .expect("mDNS daemon exists when discovery is enabled")
            .browse(&self.config.service_type)
            .map_err(mdns_error)?;
        let (tx, rx) = mpsc::unbounded_channel();
        let service_type = self.config.service_type.clone();
        let task = tokio::spawn(async move {
            let mut seen = HashMap::<String, NodeId>::new();
            while let Ok(event) = receiver.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(service) => {
                        let fullname = service.get_fullname().to_owned();
                        eprintln!(
                            "[tape-replication] resolved mDNS service {} addresses={:?} port={}",
                            fullname,
                            service.get_addresses(),
                            service.get_port()
                        );
                        if let Some(peer) = discovered_peer_from_service(&service) {
                            if peer.node_id != local_node_id {
                                eprintln!(
                                    "[tape-replication] discovered peer {} {} at {}",
                                    peer.node_id.0, peer.device_name, peer.address
                                );
                                seen.insert(fullname, peer.node_id.clone());
                                let _ = tx.send(DiscoveryEvent::PeerFound(peer));
                            }
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        if let Some(node_id) = seen.remove(&fullname) {
                            eprintln!(
                                "[tape-replication] lost mDNS peer {} ({fullname})",
                                node_id.0
                            );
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
        let Some(daemon) = self.daemon.clone() else {
            return Ok(MdnsAdvertisement {
                daemon: None,
                fullname: String::new(),
            });
        };

        let instance_name = service_instance_name(&identity.node_id, "pairing");
        let host_name = format!("{}.local.", sanitize_label(&instance_name));
        let mut properties = vec![
            (TXT_NODE_ID, identity.node_id.0.as_str()),
            (TXT_DEVICE_ID, identity.device_id.0.as_str()),
            (TXT_DEVICE_NAME, identity.device_name.as_str()),
            (TXT_PAIRING, "1"),
        ];
        let created_at_unix_ms;
        let database_size_bytes;
        if let Some(library) = &identity.library {
            properties.push((TXT_LIBRARY_ID, library.library_id.as_str()));
            properties.push((TXT_LIBRARY_NAME, library.name.as_str()));
            properties.push((
                TXT_LIBRARY_ORIGIN_NODE_ID,
                library.origin_node_id.0.as_str(),
            ));
            if let Some(created_at) = library.created_at_unix_ms {
                created_at_unix_ms = created_at.to_string();
                properties.push((TXT_LIBRARY_CREATED_AT_UNIX_MS, created_at_unix_ms.as_str()));
            }
            database_size_bytes = library.database_size_bytes.to_string();
            properties.push((
                TXT_LIBRARY_DATABASE_SIZE_BYTES,
                database_size_bytes.as_str(),
            ));
        }
        let service_info = ServiceInfo::new(
            &self.config.service_type,
            &instance_name,
            &host_name,
            (),
            port,
            properties.as_slice(),
        )
        .map_err(mdns_error)?
        .enable_addr_auto();
        let fullname = service_info.get_fullname().to_owned();
        daemon.register(service_info).map_err(mdns_error)?;
        eprintln!("[tape-replication] advertising pairing service {fullname} on port {port}");

        Ok(MdnsAdvertisement {
            daemon: Some(daemon),
            fullname,
        })
    }

    pub fn advertise_replication(
        &self,
        identity: &PairingIdentity,
        port: u16,
    ) -> Result<MdnsAdvertisement, ReplicationError> {
        let Some(daemon) = self.daemon.clone() else {
            return Ok(MdnsAdvertisement {
                daemon: None,
                fullname: String::new(),
            });
        };

        let instance_name = service_instance_name(&identity.node_id, "replication");
        let host_name = format!("{}.local.", sanitize_label(&instance_name));
        let mut properties = vec![
            (TXT_NODE_ID, identity.node_id.0.as_str()),
            (TXT_DEVICE_ID, identity.device_id.0.as_str()),
            (TXT_DEVICE_NAME, identity.device_name.as_str()),
            (TXT_REPLICATION, "1"),
        ];
        let created_at_unix_ms;
        let database_size_bytes;
        if let Some(library) = &identity.library {
            properties.push((TXT_LIBRARY_ID, library.library_id.as_str()));
            properties.push((TXT_LIBRARY_NAME, library.name.as_str()));
            properties.push((
                TXT_LIBRARY_ORIGIN_NODE_ID,
                library.origin_node_id.0.as_str(),
            ));
            if let Some(created_at) = library.created_at_unix_ms {
                created_at_unix_ms = created_at.to_string();
                properties.push((TXT_LIBRARY_CREATED_AT_UNIX_MS, created_at_unix_ms.as_str()));
            }
            database_size_bytes = library.database_size_bytes.to_string();
            properties.push((
                TXT_LIBRARY_DATABASE_SIZE_BYTES,
                database_size_bytes.as_str(),
            ));
        }
        let service_info = ServiceInfo::new(
            &self.config.service_type,
            &instance_name,
            &host_name,
            (),
            port,
            properties.as_slice(),
        )
        .map_err(mdns_error)?
        .enable_addr_auto();
        let fullname = service_info.get_fullname().to_owned();
        daemon.register(service_info).map_err(mdns_error)?;
        eprintln!("[tape-replication] advertising replication service {fullname} on port {port}");

        Ok(MdnsAdvertisement {
            daemon: Some(daemon),
            fullname,
        })
    }
}

pub struct MdnsAdvertisement {
    daemon: Option<Arc<ServiceDaemon>>,
    fullname: String,
}

impl Drop for MdnsAdvertisement {
    fn drop(&mut self) {
        if let Some(daemon) = &self.daemon {
            let _ = daemon.unregister(&self.fullname);
        }
    }
}

fn discovered_peer_from_service(service: &mdns_sd::ResolvedService) -> Option<DiscoveredPeer> {
    let service_kind = if service.get_property_val_str(TXT_PAIRING) == Some("1") {
        DiscoveredPeerService::Pairing
    } else if service.get_property_val_str(TXT_REPLICATION) == Some("1") {
        DiscoveredPeerService::Replication
    } else {
        return None;
    };

    let node_id = service.get_property_val_str(TXT_NODE_ID)?;
    let device_name = service
        .get_property_val_str(TXT_DEVICE_NAME)
        .unwrap_or("Tape")
        .to_owned();
    let address = first_reachable_address(service.get_addresses(), service.get_port())?;
    let library = advertised_library_from_service(service);

    Some(DiscoveredPeer {
        node_id: NodeId(node_id.to_owned()),
        device_name,
        address,
        service: service_kind,
        library,
    })
}

fn advertised_library_from_service(
    service: &mdns_sd::ResolvedService,
) -> Option<AdvertisedLibrary> {
    let library_id = service.get_property_val_str(TXT_LIBRARY_ID)?.to_owned();
    let name = service.get_property_val_str(TXT_LIBRARY_NAME)?.to_owned();
    let origin_node_id = service
        .get_property_val_str(TXT_LIBRARY_ORIGIN_NODE_ID)
        .map(|value| NodeId(value.to_owned()))?;
    let created_at_unix_ms = service
        .get_property_val_str(TXT_LIBRARY_CREATED_AT_UNIX_MS)
        .and_then(|value| value.parse::<i64>().ok());
    let database_size_bytes = service
        .get_property_val_str(TXT_LIBRARY_DATABASE_SIZE_BYTES)?
        .parse::<u64>()
        .ok()?;

    Some(AdvertisedLibrary {
        library_id,
        name,
        origin_node_id,
        created_at_unix_ms,
        database_size_bytes,
    })
}

fn first_reachable_address(
    addresses: &HashSet<mdns_sd::ScopedIp>,
    port: u16,
) -> Option<SocketAddr> {
    let usable_addresses = || {
        addresses
            .iter()
            .filter(|address| !address.to_ip_addr().is_unspecified())
    };

    usable_addresses()
        .filter(|address| is_routable_ipv6(address.to_ip_addr()))
        .chain(usable_addresses().filter(|address| is_routable_ipv4(address.to_ip_addr())))
        .chain(usable_addresses().filter(|address| !address.is_loopback()))
        .chain(usable_addresses())
        .next()
        .and_then(|address| scoped_to_socket_addr(address, port))
}

fn scoped_to_socket_addr(address: &mdns_sd::ScopedIp, port: u16) -> Option<SocketAddr> {
    format!("[{address}]:{port}")
        .parse()
        .ok()
        .or_else(|| Some(SocketAddr::new(address.to_ip_addr(), port)))
}

fn is_routable_ipv6(address: IpAddr) -> bool {
    let IpAddr::V6(address) = address else {
        return false;
    };
    !address.is_loopback() && !address.is_unspecified() && !address.is_unicast_link_local()
}

fn is_routable_ipv4(address: IpAddr) -> bool {
    let IpAddr::V4(address) = address else {
        return false;
    };
    !address.is_loopback() && !address.is_unspecified()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::first_reachable_address;

    #[test]
    fn first_reachable_address_prefers_routable_ipv6() {
        let addresses = HashSet::from([
            mdns_sd::ScopedIp::from(IpAddr::V6(Ipv6Addr::from(0xfd00_u128 + 42))),
            mdns_sd::ScopedIp::from(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42))),
        ]);

        assert_eq!(
            first_reachable_address(&addresses, 41_001),
            Some(SocketAddr::new(
                IpAddr::V6(Ipv6Addr::from(0xfd00_u128 + 42)),
                41_001
            ))
        );
    }

    #[test]
    fn first_reachable_address_keeps_ipv6_as_fallback() {
        let addresses = HashSet::from([mdns_sd::ScopedIp::from(IpAddr::V6(Ipv6Addr::LOCALHOST))]);

        assert_eq!(
            first_reachable_address(&addresses, 41_001),
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 41_001))
        );
    }
}

fn service_instance_name(node_id: &NodeId, role: &str) -> String {
    let suffix = node_id.0.chars().take(8).collect::<String>();
    sanitize_label(&format!("Tape-{role}-{suffix}"))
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
