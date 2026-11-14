//! The whole chain over the real network on localhost: two devices pair
//! with a code, then replicate their logs.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use common::tag;
use tape_core::ops::DeviceId;
use tape_network::identity::Identity;
use tape_network::lan::{LanConfig, LanNetwork, MemoryPeers};
use tape_network::pairing::InvitedLibrary;
use tape_replication::{LibraryId, MemoryLog, Replicator};

struct Device {
    network: Arc<LanNetwork>,
    peers: Arc<MemoryPeers>,
    log: Arc<MemoryLog>,
    replicator: Arc<Replicator<MemoryLog, LanNetwork>>,
}

impl Device {
    /// `device`: its device id in the library.
    async fn start(device: DeviceId) -> Self {
        let identity = Identity::generate().unwrap();
        let log = Arc::new(MemoryLog::new(device));
        let peers = Arc::new(MemoryPeers::new());
        peers.set_secret(Some(tape_core::ops::DiscoverySecret([7; 32])));
        let config = LanConfig {
            connect_timeout: Duration::from_secs(2),
            request_timeout: Duration::from_secs(10),
        };
        let network = Arc::new(
            LanNetwork::start(identity, peers.clone(), config)
                .await
                .unwrap(),
        );
        let replicator = Arc::new(Replicator::new(
            LibraryId::from("library-1"),
            log.clone(),
            network.clone(),
        ));
        replicator.start_server();
        Self {
            network,
            peers,
            log,
            replicator,
        }
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.network.local_addr().port()))
    }
}

#[tokio::test]
async fn two_devices_pair_then_replicate() {
    const LAPTOP: DeviceId = DeviceId(1);
    const PHONE: DeviceId = DeviceId(2);
    let laptop = Device::start(LAPTOP).await;
    let phone = Device::start(PHONE).await;
    for i in 0..300 {
        laptop.log.write(tag(&format!("laptop {i}"))).unwrap();
    }

    // The laptop invites; when the phone proves the code, the laptop trusts
    // it (the app would write AddDevice) and accepts.
    let mut invitation = laptop
        .network
        .invite(
            InvitedLibrary {
                id: "library-1".into(),
                name: "Music".into(),
                inviter: LAPTOP,
                secret: tape_core::ops::DiscoverySecret([7; 32]),
            },
            "Laptop",
            Ipv4Addr::new(192, 168, 1, 20),
        )
        .unwrap();
    let code = invitation.code;
    let laptop_peers = laptop.peers.clone();
    let inviter = tokio::spawn(async move {
        let request = invitation.requests.recv().await.unwrap();
        laptop_peers.trust(request.key, None);
        request.accept(PHONE);
    });
    let joined = phone
        .network
        .join_at(&code, laptop.address(), "Phone")
        .await
        .unwrap();
    inviter.await.unwrap();
    assert_eq!((joined.library.inviter, joined.device), (LAPTOP, PHONE));
    phone.peers.trust(joined.inviter, Some(joined.address));

    // The phone pulls the library, then writes and pushes.
    let laptop_id = tape_network::identity::peer_id_of(&joined.inviter);
    let report = phone.replicator.sync_with(&laptop_id).await.unwrap();
    assert_eq!(report.pulled, 300);
    phone.log.write(tag("phone")).unwrap();
    let report = phone.replicator.sync_with(&laptop_id).await.unwrap();
    assert_eq!(report.pushed, 2); // an Observed, then the tag

    // The laptop learned the phone's address from its requests and can
    // sync with it in turn.
    laptop.log.write(tag("laptop again")).unwrap();
    let phone_id = phone.network.identity().peer_id();
    laptop.replicator.sync_with(&phone_id).await.unwrap();
    assert_eq!(laptop.log.current_clock(), phone.log.current_clock());
    assert_eq!(laptop.log.operations().len(), phone.log.operations().len());
}

/// A peer that accepts the connection and then says nothing: the sync is
/// dropped by the caller's timeout, and shown as interrupted, not running.
#[tokio::test]
async fn a_sync_dropped_before_the_end_is_reported_interrupted() {
    let laptop = Device::start(DeviceId(1)).await;
    let silent = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let key = Identity::generate().unwrap().key();
    laptop.peers.trust(key, Some(silent.local_addr().unwrap()));
    let peer = tape_network::identity::peer_id_of(&key);

    let mut activity = laptop.replicator.activity();
    let sync = laptop.replicator.sync_with(&peer);
    let timed_out = tokio::time::timeout(Duration::from_millis(300), async {
        tokio::join!(sync, async {
            // Running while it waits for the peer.
            let running = activity
                .wait_for(|activity| activity.get(&peer).is_some_and(|p| p.running.is_some()))
                .await;
            assert!(running.is_ok());
        })
    })
    .await;
    assert!(timed_out.is_err(), "the silent peer answered");

    let state = laptop
        .replicator
        .activity()
        .borrow()
        .get(&peer)
        .cloned()
        .unwrap();
    assert_eq!(state.running, None);
    assert_eq!(
        state.last.unwrap().result,
        Err(tape_replication::ReplicationError::Interrupted)
    );
    drop(silent);
}
