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
//! as [found](Discovery::found). The secret grants nothing: connecting
//! still proves the device's key, as always.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mdns_sd::{DaemonEvent, IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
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
    announcer: Arc<Announcer>,
}

/// Announces this device under a fresh name: when the library's secret
/// changes, and when this device's addresses change.
struct Announcer {
    daemon: ServiceDaemon,
    shared: Arc<Shared>,
    /// The full name of this device's current announcement. Also
    /// serializes announcing.
    announced: Mutex<Option<String>>,
}

/// What discovery knows and decides, without the network: the listening
/// thread feeds it announcements, the app the library. Tested on its own.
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
    /// Who to recognize: the members, without this device, sorted.
    members: Vec<PeerId>,
    /// Announcements seen, by instance name: their addresses.
    seen: HashMap<String, Vec<SocketAddr>>,
}

impl Discovery {
    /// Start listening for announcements. `port` is the one this device's
    /// [`LanNetwork`](crate::lan::LanNetwork) listens on, announced to the
    /// others. Nothing is announced or recognized until
    /// [`Discovery::set_library`] gives a secret.
    ///
    /// When this device's IPv4 addresses change, it announces itself under
    /// a fresh name. mdns-sd notices the change first and announces the
    /// current name once on the new network before the new one replaces
    /// it: moving while awake (the old address goes, then a new one comes)
    /// is covered, but waking up on another network can still show the old
    /// name there, briefly.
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
        let shared = Arc::new(Shared::new(own, port, peers));
        let events = daemon.browse(SERVICE_TYPE)?;
        let monitor = daemon.monitor()?;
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
        let announcer = Arc::new(Announcer {
            daemon,
            shared,
            announced: Mutex::new(None),
        });
        let watcher = Arc::clone(&announcer);
        std::thread::Builder::new()
            .name("tape-discovery-addresses".to_owned())
            .spawn(move || {
                // Ends when the daemon shuts down.
                while let Ok(event) = monitor.recv() {
                    if !moves(&event) {
                        continue;
                    }
                    loop {
                        match monitor.recv_timeout(SETTLE) {
                            Ok(_) => continue,
                            Err(mdns_sd::RecvTimeoutError::Timeout) => break,
                            Err(mdns_sd::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    watcher.renew();
                }
            })
            .map_err(|error| DiscoveryError(error.to_string()))?;
        Ok(Self { announcer })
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

    /// Members found at an address this device did not know yet.
    pub fn found(&self) -> broadcast::Receiver<PeerId> {
        self.announcer.shared.found.subscribe()
    }
}

/// Whether this daemon event means this device moved: an IPv4 address
/// other than loopback came or went.
fn moves(event: &DaemonEvent) -> bool {
    match event {
        DaemonEvent::IpAdd(ip) | DaemonEvent::IpDel(ip) => ip.is_ipv4() && !ip.is_loopback(),
        _ => false,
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

    /// Withdraw the current announcement and, with a secret, make a new one.
    fn replace(&self, announced: &mut Option<String>, secret: Option<&DiscoverySecret>) {
        if let Some(previous) = announced.take() {
            // Its receiver only reports when it is done; nobody waits.
            let _ = self.daemon.unregister(&previous);
        }
        if let Some(secret) = secret {
            match self.announce(secret) {
                Ok(fullname) => *announced = Some(fullname),
                Err(error) => eprintln!("[tape-network] {error}"),
            }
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
}

impl Drop for Discovery {
    fn drop(&mut self) {
        // Ends both threads, which hold the announcer.
        let _ = self.announcer.daemon.shutdown();
    }
}

impl Shared {
    fn new(own: PeerId, port: u16, peers: Arc<dyn Peers>) -> Self {
        let (found, _) = broadcast::channel(64);
        Self {
            own,
            port,
            peers,
            found,
            state: Mutex::new(State::default()),
        }
    }

    /// Returns whether the secret changed (announce again). When the
    /// secret or the members changed, recognizes the announcements already
    /// seen: a device that just joined learns the secret at its first sync.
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
        for (name, addresses) in seen {
            self.recognize(&name, &addresses);
        }
        secret_changed
    }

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
                self.resolved(name, addresses);
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                if let Some(name) = instance_name(fullname) {
                    self.removed(name);
                }
            }
            _ => {}
        }
    }

    /// An announcement was resolved to these addresses.
    fn resolved(&self, name: &str, addresses: Vec<SocketAddr>) {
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

    fn removed(&self, name: &str) {
        lock(&self.state).seen.remove(name);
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
        eprintln!("[tape-network] discovery found {peer} at {addresses:?}");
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

    #[test]
    fn only_ipv4_addresses_that_come_or_go_mean_a_move() {
        let lan: IpAddr = [192, 168, 1, 20].into();
        assert!(moves(&DaemonEvent::IpAdd(lan)));
        assert!(moves(&DaemonEvent::IpDel(lan)));
        assert!(!moves(&DaemonEvent::IpAdd([127, 0, 0, 1].into())));
        assert!(!moves(&DaemonEvent::IpAdd("fe80::1".parse().unwrap())));
        assert!(!moves(&DaemonEvent::Respond("x".to_owned())));
    }

    /// Over real mDNS on loopback and a private port. Moving cannot be
    /// simulated without privileges; what it triggers can.
    #[test]
    fn a_device_that_moves_is_announced_under_a_fresh_name() {
        use crate::identity::Identity;
        use crate::lan::MemoryPeers;

        let mdns = 30_000 + (std::process::id() % 10_000) as u16;
        let start = |port| {
            let identity = Identity::generate().unwrap();
            let peers = Arc::new(MemoryPeers::new());
            let config = DiscoveryConfig {
                mdns_port: mdns,
                loopback: true,
            };
            let discovery = Discovery::start(identity.peer_id(), port, peers.clone(), config);
            (identity, peers, discovery.unwrap())
        };
        let (laptop, laptop_peers, laptop_discovery) = start(47_011);
        let (phone, phone_peers, phone_discovery) = start(47_012);
        laptop_peers.trust(phone.key(), None);
        phone_peers.trust(laptop.key(), None);
        let secret = DiscoverySecret([5; 32]);
        let members = vec![laptop.peer_id(), phone.peer_id()];
        laptop_discovery.set_library(Some(secret), members.clone());
        phone_discovery.set_library(Some(secret), members);

        let announced = |discovery: &Discovery| {
            let fullname = lock(&discovery.announcer.announced).clone().unwrap();
            instance_name(&fullname).unwrap().to_owned()
        };
        let seen_by_phone = |name: &str| {
            for _ in 0..200 {
                if lock(&phone_discovery.announcer.shared.state)
                    .seen
                    .contains_key(name)
                {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        };
        let before = announced(&laptop_discovery);
        assert!(seen_by_phone(&before), "the phone never saw the laptop");

        laptop_discovery.announcer.renew();
        let after = announced(&laptop_discovery);
        assert_ne!(before, after);
        assert!(seen_by_phone(&after), "the phone never saw the new name");
        // Still recognized: same device, same secret.
        let state = lock(&phone_discovery.announcer.shared.state);
        assert_eq!(
            recognize(&after, &secret, &state.members),
            Some(&laptop.peer_id())
        );
    }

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

    mod transitions {
        use std::net::Ipv4Addr;

        use super::*;
        use crate::identity::Identity;
        use crate::lan::MemoryPeers;

        const SECRET: DiscoverySecret = DiscoverySecret([7; 32]);

        struct Fixture {
            shared: Shared,
            peers: Arc<MemoryPeers>,
            found: broadcast::Receiver<PeerId>,
            laptop: PeerId,
            phone: PeerId,
        }

        /// This device (the laptop) trusts the phone, at no address yet.
        fn fixture() -> Fixture {
            let laptop = Identity::generate().unwrap();
            let phone = Identity::generate().unwrap();
            let peers = Arc::new(MemoryPeers::new());
            peers.trust(phone.key(), None);
            let shared = Shared::new(laptop.peer_id(), 1, peers.clone());
            let found = shared.found.subscribe();
            Fixture {
                shared,
                peers,
                found,
                laptop: laptop.peer_id(),
                phone: phone.peer_id(),
            }
        }

        fn address(last: u8, port: u16) -> SocketAddr {
            SocketAddr::from((Ipv4Addr::new(192, 168, 1, last), port))
        }

        fn found(fixture: &mut Fixture) -> Vec<PeerId> {
            std::iter::from_fn(|| fixture.found.try_recv().ok()).collect()
        }

        impl Fixture {
            fn members(&self) -> Vec<PeerId> {
                vec![self.laptop.clone(), self.phone.clone()]
            }

            fn phone_name(&self, secret: &DiscoverySecret, nonce: u8) -> String {
                beacon_name(secret, &self.phone, [nonce; NONCE_BYTES])
            }
        }

        #[test]
        fn a_member_is_found_once_at_each_new_address() {
            let mut f = fixture();
            assert!(f.shared.set_library(Some(SECRET), f.members()));
            let name = f.phone_name(&SECRET, 1);
            f.shared.resolved(&name, vec![address(20, 47_474)]);
            assert_eq!(found(&mut f), [f.phone.clone()]);
            assert_eq!(f.peers.addresses(&f.phone), [address(20, 47_474)]);

            // The same announcement again (resolved again, or a sync round
            // refreshing the library): nothing new, nothing reported.
            f.shared.resolved(&name, vec![address(20, 47_474)]);
            assert!(!f.shared.set_library(Some(SECRET), f.members()));
            assert_eq!(found(&mut f), Vec::<PeerId>::new());

            // It moved: reported again, the new address first.
            f.shared.resolved(&name, vec![address(31, 47_474)]);
            assert_eq!(found(&mut f), [f.phone.clone()]);
            assert_eq!(
                f.peers.addresses(&f.phone),
                [address(31, 47_474), address(20, 47_474)]
            );
        }

        #[test]
        fn an_announcement_seen_before_the_secret_is_recognized_once_it_arrives() {
            // The device that just joined hears the others before its first
            // sync brings the secret.
            let mut f = fixture();
            let name = f.phone_name(&SECRET, 1);
            f.shared.resolved(&name, vec![address(20, 47_474)]);
            assert_eq!(found(&mut f), Vec::<PeerId>::new());
            f.shared.set_library(Some(SECRET), f.members());
            assert_eq!(found(&mut f), [f.phone.clone()]);
        }

        #[test]
        fn an_announcement_seen_before_the_member_is_recognized_once_it_is_added() {
            let mut f = fixture();
            f.shared.set_library(Some(SECRET), vec![f.laptop.clone()]);
            let name = f.phone_name(&SECRET, 1);
            f.shared.resolved(&name, vec![address(20, 47_474)]);
            assert_eq!(found(&mut f), Vec::<PeerId>::new());
            // A new member changes nothing about the announcement.
            assert!(!f.shared.set_library(Some(SECRET), f.members()));
            assert_eq!(found(&mut f), [f.phone.clone()]);
        }

        #[test]
        fn after_a_rotation_only_the_new_secret_is_recognized() {
            let mut f = fixture();
            let rotated = DiscoverySecret([8; 32]);
            f.shared.set_library(Some(SECRET), f.members());
            assert!(f.shared.set_library(Some(rotated), f.members()));
            // The removed device still announces with the old secret.
            f.shared
                .resolved(&f.phone_name(&SECRET, 1), vec![address(20, 47_474)]);
            assert_eq!(found(&mut f), Vec::<PeerId>::new());
            assert!(f.peers.addresses(&f.phone).is_empty());
            f.shared
                .resolved(&f.phone_name(&rotated, 2), vec![address(21, 47_474)]);
            assert_eq!(found(&mut f), [f.phone.clone()]);
        }

        #[test]
        fn removed_announcements_are_forgotten_and_others_ignored() {
            let mut f = fixture();
            let name = f.phone_name(&SECRET, 1);
            f.shared.resolved(&name, vec![address(20, 47_474)]);
            f.shared.removed(&name);
            // Its own announcement, and one without addresses.
            let own = beacon_name(&SECRET, &f.laptop, [3; NONCE_BYTES]);
            f.shared.resolved(&own, vec![address(5, 47_474)]);
            f.shared.resolved(&f.phone_name(&SECRET, 4), vec![]);
            f.shared.set_library(Some(SECRET), f.members());
            assert_eq!(found(&mut f), Vec::<PeerId>::new());
            assert!(f.peers.addresses(&f.phone).is_empty());
            assert!(f.peers.addresses(&f.laptop).is_empty());
        }
    }
}
