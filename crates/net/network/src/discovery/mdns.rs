//! The transport on desktop and Android: mdns-sd, which opens its own UDP
//! multicast sockets on every interface and answers for this device itself.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use mdns_sd::{DaemonEvent, IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};

use super::{DiscoveryError, SERVICE_TYPE, Shared, Transport, lock};

pub(super) struct Mdns {
    daemon: ServiceDaemon,
    /// The full name of the current announcement, to withdraw it.
    announced: Mutex<Option<String>>,
}

impl Mdns {
    /// Listen for announcements on mDNS port `port`. Two threads, ended by
    /// [`Transport::shutdown`], feed `shared` and `moved`.
    pub(super) fn start(
        port: u16,
        loopback: bool,
        shared: Arc<Shared>,
        moved: Sender<()>,
    ) -> Result<Self, DiscoveryError> {
        let daemon = ServiceDaemon::new_with_port(port)?;
        if loopback {
            daemon.enable_interface(IfKind::LoopbackV4)?;
        }
        // The network listens on IPv4 only.
        daemon.disable_interface(IfKind::IPv6)?;
        let events = daemon.browse(SERVICE_TYPE)?;
        let monitor = daemon.monitor()?;
        std::thread::Builder::new()
            .name("tape-discovery".to_owned())
            .spawn(move || {
                // Ends when the daemon shuts down.
                while let Ok(event) = events.recv() {
                    handle(&shared, &event);
                }
            })?;
        std::thread::Builder::new()
            .name("tape-discovery-moves".to_owned())
            .spawn(move || {
                // Ends when the daemon shuts down.
                while let Ok(event) = monitor.recv() {
                    if moves(&event) && moved.send(()).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self {
            daemon,
            announced: Mutex::new(None),
        })
    }
}

impl Transport for Mdns {
    fn announce(&self, name: &str, host: &str, port: u16) -> Result<(), DiscoveryError> {
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            name,
            host,
            (),
            port,
            None::<HashMap<String, String>>,
        )?
        .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        self.daemon.register(info)?;
        *lock(&self.announced) = Some(fullname);
        Ok(())
    }

    fn withdraw(&self) {
        if let Some(fullname) = lock(&self.announced).take() {
            // Its receiver only reports when it is done; nobody waits.
            let _ = self.daemon.unregister(&fullname);
        }
    }

    fn shutdown(&self) {
        let _ = self.daemon.shutdown();
    }
}

fn handle(shared: &Shared, event: &ServiceEvent) {
    match event {
        ServiceEvent::ServiceResolved(service) => {
            let Some(name) = instance_name(&service.fullname) else {
                return;
            };
            let addresses: Vec<SocketAddr> = service
                .addresses
                .iter()
                .map(|address| address.to_ip_addr())
                .filter(IpAddr::is_ipv4)
                .map(|ip| SocketAddr::new(ip, service.port))
                .collect();
            shared.resolved(name, addresses);
        }
        ServiceEvent::ServiceRemoved(_, fullname) => {
            if let Some(name) = instance_name(fullname) {
                shared.removed(name);
            }
        }
        _ => {}
    }
}

/// Whether this daemon event means this device moved: an IPv4 address
/// other than loopback came or went.
pub(super) fn moves(event: &DaemonEvent) -> bool {
    match event {
        DaemonEvent::IpAdd(ip) | DaemonEvent::IpDel(ip) => ip.is_ipv4() && !ip.is_loopback(),
        _ => false,
    }
}

/// `<instance>._tape._tcp.local.` to `<instance>`.
pub(super) fn instance_name(fullname: &str) -> Option<&str> {
    fullname
        .strip_suffix(SERVICE_TYPE)
        .and_then(|rest| rest.strip_suffix('.'))
}
