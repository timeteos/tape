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
//! The name is drawn again whenever this device's IPv4 addresses change
//! (it left a network, or joined one), not only at start: a laptop moved
//! from home to the office without restarting would otherwise carry the
//! same name to both. See [`Discovery::start`] for what this does not
//! cover.
//!
//! A member that recognizes an announcement ([`recognize`]) remembers the
//! addresses it carries ([`Peers::remember_address`]) and reports the peer
//! as [found](Discovery::found). The secret also authenticates sync; connecting
//! still verifies the expected peer's signed key before revealing our own.
//!
//! Only the transport differs per platform ([`DiscoveryConfig`]): mdns-sd's
//! own multicast sockets on desktop and Android ([`mdns`]), the system's
//! Bonjour daemon on iOS ([`bonjour`]), where an app may not open multicast
//! sockets without a restricted entitlement. Both sit behind [`Transport`]
//! and report to the same [`Shared`] state.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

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
/// pairing welcome).
const MAX_SEEN: usize = 256;
/// Address changes come in bursts (an interface going down drops several
/// addresses, a new network brings them back): the name is drawn again once
/// they have settled for this long.
const SETTLE: Duration = Duration::from_millis(500);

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

/// How announcements travel. The default is the platform's: Bonjour on
/// iOS, mdns-sd elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryConfig {
    /// mdns-sd's own UDP multicast sockets (desktop, Android).
    Mdns {
        /// 5353, or another port for tests that must not mix with the real
        /// network.
        port: u16,
        /// Announce and listen on the loopback interface too (tests).
        loopback: bool,
    },
    /// The system's Bonjour daemon (mDNSResponder), through `dns_sd`. iOS
    /// lets apps use it without the multicast entitlement. Built on every
    /// Apple platform so that macOS tests it.
    #[cfg(target_vendor = "apple")]
    Bonjour {
        /// [`SERVICE_TYPE`], or another `_name._tcp.local.` type for tests
        /// that must not mix with real devices.
        service_type: &'static str,
    },
}

impl Default for DiscoveryConfig {
    #[cfg(target_os = "ios")]
    fn default() -> Self {
        Self::Bonjour {
            service_type: SERVICE_TYPE,
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn default() -> Self {
        Self::Mdns {
            port: mdns_sd::MDNS_PORT,
            loopback: false,
        }
    }
}

/// What [`Discovery`] needs from mDNS / DNS-SD. A transport reports the
/// instances of the service type it resolves, and loses, to
/// [`Shared::resolved`] and [`Shared::removed`], and sends `()` on its
/// `moved` channel whenever an IPv4 address it announces this device under
/// comes or goes.
trait Transport: Send + Sync {
    /// Announce this device as instance `name` on host `host`
    /// (`tape-<hex>.local.`, with this device's IPv4 addresses), at `port`.
    /// Called only when nothing is announced.
    fn announce(&self, name: &str, host: &str, port: u16) -> Result<(), DiscoveryError>;
    /// Withdraw the current announcement.
    fn withdraw(&self);
    /// Stop announcing and listening. Ends the `moved` channel.
    fn shutdown(&self);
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

impl From<std::io::Error> for DiscoveryError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// Announces this device and recognizes the members of the open library.
/// Stops when dropped.
pub struct Discovery {
    announcer: Arc<Announcer>,
    probes: Option<tokio::task::JoinHandle<()>>,
}

/// Announces this device under a fresh name when the open library or
/// this device's addresses change.
struct Announcer {
    transport: Box<dyn Transport>,
    shared: Arc<Shared>,
    /// The instance name of this device's current announcement. Also
    /// serializes announcing.
    announced: Mutex<Option<String>>,
}

/// What discovery knows and decides, without the network: the listening
/// thread feeds it announcements, the app the library. Tested on its own.
struct Shared {
    own: PeerId,
    /// The port announced; 0 while nothing listens (nothing is announced).
    port: AtomicU16,
    peers: Arc<dyn Peers>,
    found: broadcast::Sender<PeerId>,
    changed: tokio::sync::Notify,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    secret: Option<DiscoverySecret>,
    /// Who to recognize: the members, without this device, sorted.
    members: Vec<PeerId>,
    /// Announcements seen, by instance name: their addresses.
    seen: HashMap<String, Vec<SocketAddr>>,
}

impl Discovery {
    /// Start listening for announcements. `port` is the one this device's
    /// [`LanNetwork`](crate::lan::LanNetwork) listens on, announced to the
    /// others ([`Discovery::set_port`] changes it). Nothing is announced or recognized until
    /// [`Discovery::set_library`] gives a secret.
    ///
    /// When this device's IPv4 addresses change, it announces itself under
    /// a fresh name. The transport notices the change first and can
    /// announce the current name once on the new network before the new
    /// one replaces it: moving while awake (the old address goes, then a
    /// new one comes) is covered, but waking up on another network can
    /// still show the old name there, briefly.
    pub fn start(
        own: PeerId,
        port: u16,
        peers: Arc<dyn Peers>,
        config: DiscoveryConfig,
    ) -> Result<Self, DiscoveryError> {
        let shared = Arc::new(Shared::new(own, port, peers));
        let (moved, moves) = mpsc::channel();
        let transport: Box<dyn Transport> = match config {
            DiscoveryConfig::Mdns { port, loopback } => {
                Box::new(mdns::Mdns::start(port, loopback, shared.clone(), moved)?)
            }
            #[cfg(target_vendor = "apple")]
            DiscoveryConfig::Bonjour { service_type } => Box::new(bonjour::Bonjour::start(
                service_type,
                shared.clone(),
                moved,
            )?),
        };
        let announcer = Arc::new(Announcer {
            transport,
            shared,
            announced: Mutex::new(None),
        });
        let watcher = Arc::clone(&announcer);
        std::thread::Builder::new()
            .name("tape-discovery-addresses".to_owned())
            .spawn(move || {
                // Ends when the transport shuts down.
                while moves.recv().is_ok() {
                    loop {
                        match moves.recv_timeout(SETTLE) {
                            Ok(()) => continue,
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    watcher.renew();
                }
            })
            .map_err(|error| {
                announcer.transport.shutdown();
                DiscoveryError(error.to_string())
            })?;
        Ok(Self {
            announcer,
            probes: None,
        })
    }

    /// The open library: its secret and its members. Called on every sync
    /// round; does nothing unless one of them changed. Announces this
    /// device under a fresh name when the secret changes.
    pub fn set_library(&self, secret: Option<DiscoverySecret>, members: Vec<PeerId>) {
        let announcer = &self.announcer;
        let mut announced = lock(&announcer.announced);
        if announcer.shared.set_library(secret, members) {
            announcer.replace(&mut announced, secret.as_ref());
        }
    }

    /// Announce the port this device listens on now, under a fresh name, or
    /// with `None` withdraw the announcement: nothing listens (the app is
    /// in the background). Harmless when repeated.
    pub fn set_port(&self, port: Option<u16>) {
        let announcer = &self.announcer;
        let mut announced = lock(&announcer.announced);
        announcer
            .shared
            .port
            .store(port.unwrap_or(0), Ordering::Relaxed);
        let secret = lock(&announcer.shared.state).secret;
        announcer.replace(&mut announced, secret.as_ref());
    }

    /// Probe unrecognized beacons without revealing this device's identity.
    /// Requires a Tokio runtime; dropping discovery stops the probes.
    pub fn enable_probing(&mut self, network: Arc<crate::lan::LanNetwork>) {
        if let Some(task) = self.probes.take() {
            task.abort();
        }
        self.probes = Some(tokio::spawn(probe::run(
            self.announcer.shared.clone(),
            network,
        )));
    }

    /// Members found at an address this device did not know yet.
    pub fn found(&self) -> broadcast::Receiver<PeerId> {
        self.announcer.shared.found.subscribe()
    }
}

impl Announcer {
    /// This device's addresses changed: announce it under a fresh name, if
    /// it is announced at all.
    fn renew(&self) {
        let mut announced = lock(&self.announced);
        if announced.is_none() {
            return;
        }
        let secret = lock(&self.shared.state).secret;
        self.replace(&mut announced, secret.as_ref());
    }

    /// Withdraw the current announcement and, with a secret and a port,
    /// make a new one.
    fn replace(&self, announced: &mut Option<String>, secret: Option<&DiscoverySecret>) {
        if announced.take().is_some() {
            self.transport.withdraw();
        }
        let port = self.shared.port.load(Ordering::Relaxed);
        if let Some(secret) = secret
            && port != 0
        {
            let nonce: [u8; NONCE_BYTES] = rand::random();
            let name = beacon_name(secret, &self.shared.own, nonce);
            // The host name is random too: a fixed one would identify the
            // device as well as its id.
            let host = format!("tape-{}.local.", hex(&nonce));
            match self.transport.announce(&name, &host, port) {
                Ok(()) => *announced = Some(name),
                Err(error) => log::warn!("{error}"),
            }
        }
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if let Some(task) = &self.probes {
            task.abort();
        }
        // Ends the transport's threads and the address watcher, which
        // holds the announcer.
        self.announcer.transport.shutdown();
    }
}

impl Shared {
    fn new(own: PeerId, port: u16, peers: Arc<dyn Peers>) -> Self {
        let (found, _) = broadcast::channel(64);
        Self {
            own,
            port: AtomicU16::new(port),
            peers,
            found,
            changed: tokio::sync::Notify::new(),
            state: Mutex::new(State::default()),
        }
    }

    /// Returns whether the secret changed (announce again). When the
    /// secret or the members changed, recognizes the announcements already
    /// seen: a device that just joined learns the secret at its pairing welcome.
    fn set_library(&self, secret: Option<DiscoverySecret>, members: Vec<PeerId>) -> bool {
        let mut members: Vec<PeerId> = members
            .into_iter()
            .filter(|peer| *peer != self.own)
            .collect();
        members.sort();
        members.dedup();
        let mut state = lock(&self.state);
        let secret_changed = state.secret != secret;
        if !secret_changed && state.members == members {
            return false;
        }
        state.secret = secret;
        state.members = members;
        let seen: Vec<(String, Vec<SocketAddr>)> = state
            .seen
            .iter()
            .map(|(name, addresses)| (name.clone(), addresses.clone()))
            .collect();
        drop(state);
        self.changed.notify_one();
        for (name, addresses) in seen {
            self.recognize(&name, &addresses);
        }
        secret_changed
    }

    /// An announcement was resolved to these addresses (IPv4, at its
    /// port).
    fn resolved(&self, name: &str, addresses: Vec<SocketAddr>) {
        if addresses.is_empty() {
            return;
        }
        {
            let mut state = lock(&self.state);
            if state.seen.len() >= MAX_SEEN && !state.seen.contains_key(name) {
                state.seen.clear();
            }
            if state.seen.get(name) != Some(&addresses) {
                state.seen.insert(name.to_owned(), addresses.clone());
                self.changed.notify_one();
            }
        }
        self.recognize(name, &addresses);
    }

    fn removed(&self, name: &str) {
        if lock(&self.state).seen.remove(name).is_some() {
            self.changed.notify_one();
        }
    }

    /// If a member announced itself under `name`, remember its addresses;
    /// report it as found if one of them is new. (Reporting known addresses
    /// would start a sync round for nothing, every round.)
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
        let known = self.peers.addresses(&peer);
        if addresses.iter().all(|address| known.contains(address)) {
            return;
        }
        log::debug!("discovery found {peer} at {addresses:?}");
        // Remembered in reverse so that the first address ends up first.
        for address in addresses.iter().rev() {
            self.peers.remember_address(&peer, *address);
        }
        let _ = self.found.send(peer);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(target_vendor = "apple")]
mod bonjour;
mod mdns;
mod probe;

#[cfg(test)]
mod tests;
