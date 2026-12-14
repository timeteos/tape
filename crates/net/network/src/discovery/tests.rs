use super::*;
use std::net::IpAddr;

#[test]
fn only_ipv4_addresses_that_come_or_go_mean_a_move() {
    use mdns::moves;
    use mdns_sd::DaemonEvent;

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
    let mdns = 30_000 + (std::process::id() % 10_000) as u16;
    let config = DiscoveryConfig::Mdns {
        port: mdns,
        loopback: true,
    };
    announced_under_a_fresh_name(&config, 47_011, 47_012);
}

/// The same through the system's Bonjour, under a private service type.
#[cfg(target_os = "macos")]
#[test]
fn a_device_that_moves_is_announced_under_a_fresh_name_with_bonjour() {
    let config = DiscoveryConfig::Bonjour {
        service_type: "_tape-test._tcp.local.",
    };
    announced_under_a_fresh_name(&config, 47_013, 47_014);
}

fn announced_under_a_fresh_name(config: &DiscoveryConfig, laptop_port: u16, phone_port: u16) {
    use crate::identity::Identity;
    use crate::lan::MemoryPeers;

    let start = |port| {
        let identity = Identity::generate().unwrap();
        let peers = Arc::new(MemoryPeers::new());
        let discovery = Discovery::start(identity.peer_id(), port, peers.clone(), config.clone());
        (identity, peers, discovery.unwrap())
    };
    let (laptop, laptop_peers, laptop_discovery) = start(laptop_port);
    let (phone, phone_peers, phone_discovery) = start(phone_port);
    laptop_peers.trust(phone.key(), None);
    phone_peers.trust(laptop.key(), None);
    let secret = DiscoverySecret([5; 32]);
    let members = vec![laptop.peer_id(), phone.peer_id()];
    laptop_discovery.set_library(Some(secret), members.clone());
    phone_discovery.set_library(Some(secret), members);

    let announced = |discovery: &Discovery| lock(&discovery.announcer.announced).clone().unwrap();
    let seen_by_phone = |name: &str, seen: bool| {
        for _ in 0..200 {
            if lock(&phone_discovery.announcer.shared.state)
                .seen
                .contains_key(name)
                == seen
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    };
    let before = announced(&laptop_discovery);
    assert!(
        seen_by_phone(&before, true),
        "the phone never saw the laptop"
    );

    laptop_discovery.announcer.renew();
    let after = announced(&laptop_discovery);
    assert_ne!(before, after);
    assert!(
        seen_by_phone(&after, true),
        "the phone never saw the new name"
    );
    assert!(
        seen_by_phone(&before, false),
        "the old name was never withdrawn"
    );
    // No port, no announcement; a new port is announced under a new name.
    laptop_discovery.set_port(None);
    assert!(lock(&laptop_discovery.announcer.announced).is_none());
    assert!(seen_by_phone(&after, false), "the name was not withdrawn");
    laptop_discovery.set_port(None);
    laptop_discovery.set_port(Some(laptop_port + 100));
    let renewed = announced(&laptop_discovery);
    assert_ne!(after, renewed);
    assert!(
        seen_by_phone(&renewed, true),
        "the new port was not announced"
    );
    let seen_port = |name: &str| {
        lock(&phone_discovery.announcer.shared.state).seen[name]
            .first()
            .map(SocketAddr::port)
    };
    assert_eq!(seen_port(&renewed), Some(laptop_port + 100));
    let after = renewed;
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
    use mdns::instance_name;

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
    fn after_a_library_switch_only_its_secret_is_recognized() {
        let mut f = fixture();
        let other_library = DiscoverySecret([8; 32]);
        f.shared.set_library(Some(SECRET), f.members());
        assert!(f.shared.set_library(Some(other_library), f.members()));
        // The removed device still announces with the old secret.
        f.shared
            .resolved(&f.phone_name(&SECRET, 1), vec![address(20, 47_474)]);
        assert_eq!(found(&mut f), Vec::<PeerId>::new());
        assert!(f.peers.addresses(&f.phone).is_empty());
        f.shared
            .resolved(&f.phone_name(&other_library, 2), vec![address(21, 47_474)]);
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
