//! Finding members again on a local network (ADR 0004, "Finding members
//! again").
//!
//! Remembered addresses go stale: DHCP hands out new ones, the laptop moves
//! from home to the office, the phone switches from Wi-Fi to a cable. So
//! each device also announces itself over mDNS / DNS-SD, as an instance of
//! [`SERVICE_TYPE`], under a name only the members of its library
//! recognize ([`beacon_name`]): a random nonce, then
//! `HMAC-SHA256(discovery secret, "tape discovery" | nonce | peer id)`,
//! truncated. Without the secret, two announcements of one device look like
//! two unrelated devices, so nobody can follow a device from one network to
//! the next.
//!
//! A member that recognizes an announcement ([`recognize`]) remembers the
//! addresses it carries ([`Peers::remember_address`]) and reports the peer
//! as [found](Discovery::found). The secret grants nothing: connecting
//! still proves the device's key, as always.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use ring::hmac;
use tape_core::ops::DiscoverySecret;
use tokio::sync::broadcast;

use crate::PeerId;
use crate::lan::Peers;

/// The DNS-SD service type every device announces.
pub const SERVICE_TYPE: &str = "_tape._tcp.local.";

const NONCE_BYTES: usize = 8;
const TAG_BYTES: usize = 8;
const CONTEXT: &[u8] = b"tape discovery";
/// Announcements kept, to recognize them again when the member list or the
/// secret changes (the device that just joined learns the secret at its
/// first sync).
const MAX_SEEN: usize = 256;

/// The name a device announces itself under: the nonce and the tag, in
/// hex (32 characters).
pub fn beacon_name(secret: &DiscoverySecret, peer: &PeerId, nonce: [u8; NONCE_BYTES]) -> String {
    let mut name = hex(&nonce);
    name.push_str(&hex(&tag(secret, peer, &nonce)));
    name
}

/// Which of `candidates` announced itself under `name`, if any.
pub fn recognize<'a>(
    name: &str,
    secret: &DiscoverySecret,
    candidates: impl IntoIterator<Item = &'a PeerId>,
) -> Option<&'a PeerId> {
    let bytes = unhex(name)?;
    let (nonce, announced) = bytes.split_first_chunk::<NONCE_BYTES>()?;
    let announced: &[u8; TAG_BYTES] = announced.try_into().ok()?;
    // Not compared in constant time: a forged name that matches only says
    // where a member might be, and connecting there proves its key.
    candidates
        .into_iter()
        .find(|peer| tag(secret, peer, nonce) == *announced)
}

fn tag(secret: &DiscoverySecret, peer: &PeerId, nonce: &[u8; NONCE_BYTES]) -> [u8; TAG_BYTES] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret.0);
    let mut context = hmac::Context::with_key(&key);
    context.update(CONTEXT);
    context.update(nonce);
    context.update(peer.0.as_bytes());
    let mac = context.sign();
    let (tag, _) = mac
        .as_ref()
        .split_first_chunk::<TAG_BYTES>()
        .expect("32 bytes");
    *tag
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryConfig {
    /// The mDNS port: 5353, or another one for tests that must not mix with
    /// the real network.
    pub mdns_port: u16,
    /// Announce and listen on the loopback interface too (tests).
    pub loopback: bool,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            mdns_port: mdns_sd::MDNS_PORT,
            loopback: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryError(String);

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "local network discovery: {}", self.0)
    }
}

impl std::error::Error for DiscoveryError {}

impl From<mdns_sd::Error> for DiscoveryError {
    fn from(error: mdns_sd::Error) -> Self {
        Self(error.to_string())
    }
}

/// Announces this device and recognizes the members of the open library.
/// Stops when dropped.
pub struct Discovery {
    daemon: ServiceDaemon,
    shared: Arc<Shared>,
}

struct Shared {
    own: PeerId,
    port: u16,
    peers: Arc<dyn Peers>,
    found: broadcast::Sender<PeerId>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    secret: Option<DiscoverySecret>,
    /// Who to recognize: the members, without this device.
    members: Vec<PeerId>,
    /// The full name of this device's current announcement.
    announced: Option<String>,
    /// Announcements seen, by instance name: their addresses.
    seen: HashMap<String, Vec<SocketAddr>>,
}

impl Discovery {
    /// Start listening for announcements. `port` is the one this device's
    /// [`LanNetwork`](crate::lan::LanNetwork) listens on, announced to the
    /// others. Nothing is announced or recognized until
    /// [`Discovery::set_library`] gives a secret.
    pub fn start(
        own: PeerId,
        port: u16,
        peers: Arc<dyn Peers>,
        config: DiscoveryConfig,
    ) -> Result<Self, DiscoveryError> {
        let daemon = ServiceDaemon::new_with_port(config.mdns_port)?;
        if config.loopback {
            daemon.enable_interface(IfKind::LoopbackV4)?;
        }
        // The network listens on IPv4 only.
        daemon.disable_interface(IfKind::IPv6)?;
        let (found, _) = broadcast::channel(64);
        let shared = Arc::new(Shared {
            own,
            port,
            peers,
            found,
            state: Mutex::new(State::default()),
        });
        let events = daemon.browse(SERVICE_TYPE)?;
        let listener = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("tape-discovery".to_owned())
            .spawn(move || {
                // Ends when the daemon shuts down.
                while let Ok(event) = events.recv() {
                    listener.handle(&event);
                }
            })
            .map_err(|error| DiscoveryError(error.to_string()))?;
        Ok(Self { daemon, shared })
    }

    /// The open library: its secret and its members. Announces this device
    /// under a fresh name when the secret changes, and recognizes the
    /// announcements already seen.
    pub fn set_library(&self, secret: Option<DiscoverySecret>, members: Vec<PeerId>) {
        let mut state = lock(&self.shared.state);
        state.members = members
            .into_iter()
            .filter(|peer| *peer != self.shared.own)
            .collect();
        if state.secret != secret {
            if let Some(previous) = state.announced.take() {
                // Its receiver only reports when it is done; nobody waits.
                let _ = self.daemon.unregister(&previous);
            }
            state.secret = secret;
            if let Some(secret) = &secret {
                match self.announce(secret) {
                    Ok(fullname) => state.announced = Some(fullname),
                    Err(error) => eprintln!("[tape-network] {error}"),
                }
            }
        }
        let seen: Vec<(String, Vec<SocketAddr>)> = state
            .seen
            .iter()
            .map(|(name, addresses)| (name.clone(), addresses.clone()))
            .collect();
        drop(state);
        for (name, addresses) in seen {
            self.shared.recognize(&name, &addresses);
        }
    }

    fn announce(&self, secret: &DiscoverySecret) -> Result<String, DiscoveryError> {
        let nonce: [u8; NONCE_BYTES] = rand::random();
        let name = beacon_name(secret, &self.shared.own, nonce);
        // The host name is random too: a fixed one would identify the
        // device as well as its id.
        let host = format!("tape-{}.local.", hex(&nonce));
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &name,
            &host,
            (),
            self.shared.port,
            None::<HashMap<String, String>>,
        )?
        .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        self.daemon.register(info)?;
        Ok(fullname)
    }

    /// Members recognized on the network, as they are found.
    pub fn found(&self) -> broadcast::Receiver<PeerId> {
        self.shared.found.subscribe()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

impl Shared {
    fn handle(&self, event: &ServiceEvent) {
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
                if addresses.is_empty() {
                    return;
                }
                {
                    let mut state = lock(&self.state);
                    if state.seen.len() >= MAX_SEEN && !state.seen.contains_key(name) {
                        state.seen.clear();
                    }
                    state.seen.insert(name.to_owned(), addresses.clone());
                }
                self.recognize(name, &addresses);
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                if let Some(name) = instance_name(fullname) {
                    lock(&self.state).seen.remove(name);
                }
            }
            _ => {}
        }
    }

    fn recognize(&self, name: &str, addresses: &[SocketAddr]) {
        let peer = {
            let state = lock(&self.state);
            let Some(secret) = &state.secret else {
                return;
            };
            match recognize(name, secret, &state.members) {
                Some(peer) => peer.clone(),
                None => return,
            }
        };
        // Remembered in reverse so that the first address ends up first.
        for address in addresses.iter().rev() {
            self.peers.remember_address(&peer, *address);
        }
        let _ = self.found.send(peer);
    }
}

/// `<instance>._tape._tcp.local.` to `<instance>`.
fn instance_name(fullname: &str) -> Option<&str> {
    fullname
        .strip_suffix(SERVICE_TYPE)
        .and_then(|rest| rest.strip_suffix('.'))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(n: u64) -> PeerId {
        PeerId(format!("{n:016x}"))
    }

    #[test]
    fn members_recognize_each_other_and_nobody_else_does() {
        let secret = DiscoverySecret([7; 32]);
        let members = [peer(1), peer(2), peer(3)];
        let name = beacon_name(&secret, &peer(2), [5; NONCE_BYTES]);
        assert_eq!(name.len(), 32);
        assert_eq!(recognize(&name, &secret, &members), Some(&peer(2)));
        // Another secret (another library, or a removed device that kept
        // the old one) recognizes nobody.
        assert_eq!(recognize(&name, &DiscoverySecret([8; 32]), &members), None);
        // Not a member.
        assert_eq!(recognize(&name, &secret, &[peer(1), peer(3)]), None);
    }

    #[test]
    fn each_announcement_looks_unrelated_to_the_previous_one() {
        let secret = DiscoverySecret([7; 32]);
        let first = beacon_name(&secret, &peer(2), [1; NONCE_BYTES]);
        let second = beacon_name(&secret, &peer(2), [2; NONCE_BYTES]);
        assert_ne!(first[16..], second[16..]);
        assert_eq!(recognize(&second, &secret, &[peer(2)]), Some(&peer(2)));
    }

    #[test]
    fn malformed_names_are_ignored() {
        let secret = DiscoverySecret([7; 32]);
        let members = [peer(1)];
        let name = beacon_name(&secret, &peer(1), [5; NONCE_BYTES]);
        for bad in [
            "",
            "printer",
            &name[..30],
            &format!("{name}00"),
            &name.replace(&name[..2], "zz"),
            "é".repeat(16).as_str(),
        ] {
            assert_eq!(recognize(bad, &secret, &members), None, "{bad:?}");
        }
        let mut flipped = name.into_bytes();
        flipped[31] = if flipped[31] == b'0' { b'1' } else { b'0' };
        let flipped = String::from_utf8(flipped).unwrap();
        assert_eq!(recognize(&flipped, &secret, &members), None);
    }

    #[test]
    fn instance_names_are_read_from_full_names() {
        assert_eq!(instance_name("abc._tape._tcp.local."), Some("abc"));
        assert_eq!(instance_name("abc._http._tcp.local."), None);
    }
}
