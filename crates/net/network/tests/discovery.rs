//! Finding members again over real mDNS, on loopback and a private port so
//! that the test does not mix with the real network.

#![cfg(feature = "lan")]

use std::sync::Arc;
use std::time::Duration;

use tape_core::ops::DiscoverySecret;
use tape_network::PeerId;
use tape_network::discovery::{Discovery, DiscoveryConfig};
use tape_network::identity::Identity;
use tape_network::lan::{MemoryPeers, Peers};

struct Device {
    key: tape_core::ops::DeviceKey,
    peer: PeerId,
    peers: Arc<MemoryPeers>,
    discovery: Discovery,
}

fn device(port: u16, mdns_port: u16) -> Device {
    let identity = Identity::generate().unwrap();
    let peers = Arc::new(MemoryPeers::new());
    let config = DiscoveryConfig {
        mdns_port,
        loopback: true,
    };
    let discovery = Discovery::start(identity.peer_id(), port, peers.clone(), config).unwrap();
    Device {
        key: identity.key(),
        peer: identity.peer_id(),
        peers,
        discovery,
    }
}

/// A port for mDNS that no other test (and no real responder) uses.
fn mdns_port(offset: u16) -> u16 {
    40_000 + (std::process::id() % 10_000) as u16 + offset
}

/// Wait until `found` reports `peer`. The receiver must be taken before the
/// announcements start, so that none is missed.
async fn found(mut found: tokio::sync::broadcast::Receiver<PeerId>, peer: &PeerId) -> bool {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match found.recv().await {
                Ok(seen) if seen == *peer => return,
                Ok(_) => {}
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .is_ok()
}

/// Rejections (another secret, not a member, known addresses) are tested
/// deterministically in `src/discovery.rs`; this is the real thing, end to
/// end.
#[tokio::test(flavor = "multi_thread")]
async fn members_find_each_other_at_their_new_address() {
    let mdns = mdns_port(0);
    let laptop = device(47_001, mdns);
    let phone = device(47_002, mdns);
    // They trust each other but have no address.
    laptop.peers.trust(phone.key, None);
    phone.peers.trust(laptop.key, None);

    let secret = DiscoverySecret([3; 32]);
    let members = vec![laptop.peer.clone(), phone.peer.clone()];
    let laptop_found = laptop.discovery.found();
    let phone_found = phone.discovery.found();
    laptop.discovery.set_library(Some(secret), members.clone());
    phone.discovery.set_library(Some(secret), members);
    assert!(
        found(laptop_found, &phone.peer).await,
        "the laptop did not find the phone"
    );
    assert!(
        found(phone_found, &laptop.peer).await,
        "the phone did not find the laptop"
    );
    // At the port it announced, on whichever interface the announcement
    // was resolved first (loopback or the machine's network).
    let addresses = laptop.peers.addresses(&phone.peer);
    assert!(!addresses.is_empty());
    assert!(
        addresses.iter().all(|address| address.port() == 47_002),
        "{addresses:?}"
    );
}
