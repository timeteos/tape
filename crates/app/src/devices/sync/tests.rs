use super::*;
use tape_network::identity::Identity;

/// Rapid updates (discovery reports several addresses at once) are
/// stored in the order they happened, and found again after a restart.
#[test]
fn remembered_addresses_survive_a_restart_in_order() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.db");
    let open = || runtime.block_on(ConfigStore::open(path.clone())).unwrap();
    let own = Identity::generate().unwrap().key();
    let peer = PeerId::from("00000000000000aa");
    let address = |last: u8| SocketAddr::from(([192, 168, 1, last], 47474));

    let store = open();
    let peers = AppPeers::new(own, HashMap::new(), store.clone(), runtime.handle());
    for last in [1, 2, 3, 2, 4, 5, 6, 3] {
        peers.remember_address(&peer, address(last));
    }
    let expected = vec![address(3), address(6), address(5), address(4)];
    assert_eq!(peers.addresses(&peer), expected);

    // Stored by a background writer: wait for it.
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while store.peer_addresses().await.unwrap().get(&peer) != Some(&expected) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("addresses stored in order")
    });
    drop((peers, store));

    let store = open();
    let stored = runtime.block_on(store.peer_addresses()).unwrap();
    let restarted = AppPeers::new(own, stored, store, runtime.handle());
    assert_eq!(restarted.addresses(&peer), expected);
}

#[test]
fn a_device_listed_twice_is_trusted_until_its_last_row_goes() {
    // Two concurrent pairings of the tablet (ADR 0001,
    // AddDevice): two rows, one key.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = runtime
        .block_on(ConfigStore::open(dir.path().join("device.db")))
        .unwrap();
    let own = Identity::generate().unwrap().key();
    let tablet = Identity::generate().unwrap().key();
    let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
    let row = |id: u64| Device {
        id: DeviceId(id),
        key: tablet,
        name: "Tablet".to_owned(),
    };
    let peer = peer_id_of(&tablet);
    peers.set_members(&[row(1), row(2)]);
    assert_eq!(peers.trusted_key(&peer), Some(tablet));
    assert_eq!(peers.sync_targets(), vec![peer.clone()]);
    peers.set_members(&[row(2)]);
    assert!(peers.is_member(&peer));
    peers.set_members(&[]);
    assert_eq!(peers.trusted_key(&peer), None);
    assert!(!peers.is_member(&peer));
}

#[test]
fn the_inviter_is_trusted_until_it_is_a_member() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = runtime
        .block_on(ConfigStore::open(dir.path().join("config.db")))
        .unwrap();
    let own = Identity::generate().unwrap().key();
    let inviter = Identity::generate().unwrap().key();
    let other = Identity::generate().unwrap().key();
    let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
    let device = |key: DeviceKey| Device {
        id: DeviceId(u64::from_str_radix(&peer_id_of(&key).0, 16).unwrap()),
        key,
        name: "device".to_owned(),
    };

    peers.trust_inviter(inviter, SocketAddr::from(([192, 168, 1, 2], 47474)));
    assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), Some(inviter));
    // A member list without it (not synced yet) keeps trusting it.
    peers.set_members(&[device(own), device(other)]);
    assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), Some(inviter));
    assert_eq!(peers.sync_targets().len(), 2);
    // Once it is a member, it is trusted as such, and only as long.
    peers.set_members(&[device(own), device(inviter)]);
    peers.set_members(&[device(own)]);
    assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), None);
    // This device never trusts itself.
    assert_eq!(peers.trusted_key(&peer_id_of(&own)), None);
    assert!(peers.sync_targets().is_empty());
}

#[test]
fn activity_becomes_each_device_sync_status() {
    use tape_core::ops::{Clock, DeviceId, Timestamp};
    use tape_replication::{Outcome, PeerActivity, Progress, SyncReport};

    let phone = PeerId::from("00000000000000aa");
    let tablet = PeerId::from("00000000000000bb");
    let ok = |at: u64, report: SyncReport| Outcome {
        at: Timestamp(at),
        result: Ok(report),
    };
    let failed = |at: u64, error: ReplicationError| Outcome {
        at: Timestamp(at),
        result: Err(error),
    };
    let mut last_synced = HashMap::new();

    // The phone synced; the tablet is being synced.
    let progress = Progress {
        received: 3,
        to_receive: 10,
        sent: 0,
        to_send: 0,
    };
    let activity: Activity = [
        (
            phone.clone(),
            PeerActivity {
                running: None,
                last: Some(ok(1_000, SyncReport::default())),
            },
        ),
        (
            tablet.clone(),
            PeerActivity {
                running: Some(progress),
                last: None,
            },
        ),
    ]
    .into();
    let shown = device_sync(&activity, &mut last_synced);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            progress: None,
            last_synced_at_ms: Some(1_000),
            problem: None,
        }
    );
    assert_eq!(shown[&tablet.0].progress.unwrap().received, 3);
    assert_eq!(shown[&tablet.0].last_synced_at_ms, None);

    // The phone left the network: unreachable, but its last sync is
    // still known. The tablet's clock is a week ahead.
    let mut held = Clock::new();
    held.set(DeviceId(0xbb), 4);
    let activity: Activity = [
        (
            phone.clone(),
            PeerActivity {
                running: None,
                last: Some(failed(
                    2_000,
                    ReplicationError::Network(NetworkError::Unreachable(phone.clone())),
                )),
            },
        ),
        (
            tablet.clone(),
            PeerActivity {
                running: None,
                last: Some(ok(
                    2_000,
                    SyncReport {
                        held,
                        ..SyncReport::default()
                    },
                )),
            },
        ),
    ]
    .into();
    let shown = device_sync(&activity, &mut last_synced);
    assert_eq!(shown[&phone.0].problem, Some(SyncProblem::Unreachable));
    assert_eq!(shown[&phone.0].last_synced_at_ms, Some(1_000));
    assert_eq!(shown[&tablet.0].problem, Some(SyncProblem::ClockAhead));
    assert_eq!(shown[&tablet.0].last_synced_at_ms, Some(2_000));

    for (error, problem) in [
        (ReplicationError::Interrupted, SyncProblem::Interrupted),
        (
            ReplicationError::Remote(RemoteError::WrongLibrary {
                served: LibraryId::from("other"),
            }),
            SyncProblem::LibraryNotOpen,
        ),
        (
            ReplicationError::Protocol("bad".into()),
            SyncProblem::Failed("protocol violation: bad".into()),
        ),
    ] {
        assert_eq!(sync_problem(&error), problem);
    }
}
