use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use tape_network::pairing::{Channel, private_addresses};
use tokio::net::TcpStream;
use tokio::task::JoinSet;

use crate::{Code, Error, NativeLinks, channel};

/// Also in `ApplePeer.swift` and the iOS app's `NSBonjourServices`.
const SERVICE_TYPE: &str = "_tape-share._tcp.local.";

/// Stops announcing or looking when dropped.
pub(crate) struct Daemon(ServiceDaemon);

impl Daemon {
    fn start() -> Result<Self, Error> {
        let daemon = Self(ServiceDaemon::new().map_err(failed)?);
        // Sessions use IPv4 only.
        daemon.0.disable_interface(IfKind::IPv6).map_err(failed)?;
        Ok(daemon)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Withdraws the announcement first.
        let _ = self.0.shutdown();
    }
}

pub(crate) fn announce(code: &Code, port: u16) -> Result<Daemon, Error> {
    if private_addresses().is_empty() {
        return Err(Error::Offline);
    }
    let name = code.service();
    let daemon = Daemon::start()?;
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &name,
        &format!("tape-share-{name}.local."),
        (),
        port,
        None::<HashMap<String, String>>,
    )
    .map_err(failed)?
    .enable_addr_auto();
    daemon.0.register(info).map_err(failed)?;
    Ok(daemon)
}

/// Looks until the caller gives up.
pub(crate) async fn connect(
    _: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    _: u16,
) -> Result<(Channel, ()), Error> {
    if private_addresses().is_empty() {
        return Err(Error::Offline);
    }
    let daemon = Daemon::start()?;
    let events = daemon.0.browse(SERVICE_TYPE).map_err(failed)?;
    let wanted = format!("{}.{SERVICE_TYPE}", code.service());
    while let Ok(event) = events.recv_async().await {
        let ServiceEvent::ServiceResolved(service) = event else {
            continue;
        };
        if service.fullname != wanted {
            continue;
        }
        // A device lists its virtual interfaces too: only some answer.
        let mut dials = JoinSet::new();
        for address in &service.addresses {
            if let IpAddr::V4(ip) = address.to_ip_addr() {
                dials.spawn(TcpStream::connect(SocketAddr::from((ip, service.port))));
            }
        }
        while let Some(dialed) = dials.join_next().await {
            if let Ok(Ok(tcp)) = dialed
                && let Ok(channel) = channel::authenticate(tcp, code).await
            {
                return Ok((channel, ()));
            }
        }
    }
    Err(Error::NotFound)
}

fn failed(error: mdns_sd::Error) -> Error {
    Error::Protocol(error.to_string())
}
