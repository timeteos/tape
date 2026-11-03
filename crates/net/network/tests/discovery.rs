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

async fn found(discovery: &Discovery, peer: &PeerId) -> bool {
    let mut found = discovery.found();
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

#[tokio::test(flavor = "multi_thread")]
async fn members_find_each_other_at_their_new_address() {
    let mdns = mdns_port(0);
    let laptop = device(47_001, mdns);
    let phone = device(47_002, mdns);
    // They trust each other but have no address.
    laptop.peers.trust(phone.key, None);
    phone.peers.trust(laptop.key, None);

    let secret = DiscoverySecret([3; 32]);
    let phone_found = {
        let laptop_discovery = &laptop.discovery;
        let wait = found(laptop_discovery, &phone.peer);
        laptop
            .discovery
            .set_library(Some(secret), vec![laptop.peer.clone(), phone.peer.clone()]);
        phone
            .discovery
            .set_library(Some(secret), vec![laptop.peer.clone(), phone.peer.clone()]);
        wait.await
    };
    assert!(phone_found, "the laptop did not find the phone");
    // At the port it announced, on whichever interface the announcement
    // was resolved first (loopback or the machine's network).
    let addresses = laptop.peers.addresses(&phone.peer);
    assert!(!addresses.is_empty());
    assert!(
        addresses.iter().all(|address| address.port() == 47_002),
        "{addresses:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_with_another_secret_is_not_recognized() {
    let mdns = mdns_port(1);
    let laptop = device(47_003, mdns);
    let phone = device(47_004, mdns);
    let removed = device(47_005, mdns);
    laptop.peers.trust(phone.key, None);
    laptop.peers.trust(removed.key, None);

    // The laptop rotated the secret when it removed a device, which kept
    // the old one. (It is still trusted here, to show that the secret
    // alone decides.)
    let members = vec![
        laptop.peer.clone(),
        phone.peer.clone(),
        removed.peer.clone(),
    ];
    let old = DiscoverySecret([1; 32]);
    let new = DiscoverySecret([2; 32]);
    removed.discovery.set_library(Some(old), members.clone());
    let wait = found(&laptop.discovery, &phone.peer);
    laptop.discovery.set_library(Some(new), members.clone());
    phone.discovery.set_library(Some(new), members);
    assert!(wait.await, "the laptop did not find the phone");
    // By now the laptop has seen the removed device's announcement too.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(laptop.peers.addresses(&removed.peer).is_empty());
}
