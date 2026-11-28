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
        platform: None,
        id: DeviceId(id),
        key: tablet,
        name: "Tablet".to_owned(),
    };
    let peer = peer_id_of(&tablet);
    peers.set_members(&[row(1), row(2)]);
    assert_eq!(peers.known_key(&peer), Some(tablet));
    assert_eq!(peers.sync_targets(), vec![peer.clone()]);
    peers.set_members(&[row(2)]);
    assert!(peers.is_member(&peer));
    peers.set_members(&[]);
    assert_eq!(peers.known_key(&peer), None);
    assert!(!peers.is_member(&peer));
}

#[test]
fn secret_holders_with_unknown_keys_are_allowed_until_removed() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = runtime
        .block_on(ConfigStore::open(dir.path().join("config.db")))
        .unwrap();
    let own = Identity::generate().unwrap().key();
    let other = Identity::generate().unwrap().key();
    let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
    write(&peers.trust).secret = Some(DiscoverySecret([7; 32]));
    assert!(peers.allows(&other));
    assert!(!peers.allows(&own));
    write(&peers.trust).removed.push(other);
    assert!(!peers.allows(&other));
    peers.clear();
    assert_eq!(peers.discovery_secret(), None);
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
    let (shown, changed) = device_sync(&activity, &mut last_synced);
    assert!(changed);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            progress: None,
            last_synced_at_ms: Some(1_000),
            reachable: true,
            problem: None,
        }
    );
    assert_eq!(shown[&tablet.0].progress.unwrap().received, 3);
    assert_eq!(shown[&tablet.0].last_synced_at_ms, None);
    assert!(!shown[&tablet.0].reachable);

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
    let (shown, changed) = device_sync(&activity, &mut last_synced);
    assert!(changed);
    assert_eq!(shown[&phone.0].problem, Some(SyncProblem::Unreachable));
    assert_eq!(shown[&phone.0].last_synced_at_ms, Some(1_000));
    assert!(!shown[&phone.0].reachable);
    assert_eq!(shown[&tablet.0].problem, Some(SyncProblem::ClockAhead));
    assert_eq!(shown[&tablet.0].last_synced_at_ms, Some(2_000));
    assert!(shown[&tablet.0].reachable);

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

#[test]
fn peer_last_synced_survives_restart_and_starts_unreachable() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.db");
    let library_id = tape_core::LibraryId("lib-1".into());
    let peer = PeerId::from("00000000000000aa");

    runtime.block_on(async {
        let store = ConfigStore::open(path.clone()).await.unwrap();
        let mut map = HashMap::new();
        map.insert(peer.clone(), 1_700_000_000_000);
        store.set_peer_last_synced(&library_id, &map).await.unwrap();
    });

    let loaded = runtime.block_on(async {
        let store = ConfigStore::open(path.clone()).await.unwrap();
        store.peer_last_synced(&library_id).await
    });
    assert_eq!(loaded.get(&peer), Some(&1_700_000_000_000));

    let initial = initial_device_sync(&loaded);
    assert_eq!(
        initial[&peer.0],
        DeviceSyncViewModel {
            progress: None,
            last_synced_at_ms: Some(1_700_000_000_000),
            reachable: false,
            problem: None,
        }
    );
    assert!(!initial[&peer.0].can_provide_files());
}

#[test]
fn forget_library_clears_peer_last_synced() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.db");
    let library_id = tape_core::LibraryId("lib-forget".into());
    let peer = PeerId::from("00000000000000bb");

    runtime.block_on(async {
        let store = ConfigStore::open(path).await.unwrap();
        store
            .record_peer_synced(&library_id, &peer, 1_700_000_000_000)
            .await
            .unwrap();
        assert_eq!(
            store.peer_last_synced(&library_id).await.get(&peer),
            Some(&1_700_000_000_000)
        );
        store.forget_library(&library_id).await.unwrap();
        assert!(store.peer_last_synced(&library_id).await.is_empty());
    });
}

#[test]
fn self_last_synced_uses_only_current_members() {
    let make = |id: &str, this_device: bool, at_ms: Option<u64>| DeviceViewModel {
        platform: None,
        id: id.into(),
        peer: format!("peer-{id}"),
        name: id.into(),
        this_device,
        sync: DeviceSyncViewModel {
            last_synced_at_ms: at_ms,
            ..Default::default()
        },
    };
    let mut devices = vec![
        make("self", true, None),
        make("phone", false, Some(1_000)),
        make("tablet", false, Some(2_500)),
    ];
    crate::state::app::update_self_last_synced(&mut devices);
    assert_eq!(devices[0].sync.last_synced_at_ms, Some(2_500));

    // Removing the tablet drops its timestamp from this device's last synced time.
    devices.pop();
    crate::state::app::update_self_last_synced(&mut devices);
    assert_eq!(devices[0].sync.last_synced_at_ms, Some(1_000));

    // With no other members, this device has no last synced time.
    devices.pop();
    crate::state::app::update_self_last_synced(&mut devices);
    assert_eq!(devices[0].sync.last_synced_at_ms, None);
}

#[test]
fn sync_now_without_network_reports_unavailable() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = crate::TapeAppConfig::new("test-machine", dir.path().join("device.db"));
    let app = crate::TapeApp::open(config).unwrap();

    let mut sessions = app.watch_session();
    runtime.block_on(async {
        let onboarding = loop {
            if let crate::StateView::Onboarding(onboarding) = app.view_state() {
                break onboarding;
            }
            sessions.changed().await.unwrap();
        };
        onboarding
            .commands
            .dispatch(crate::OnboardingCommand::CreateLibrary {
                name: "Offline".into(),
            })
            .unwrap();
        let app_view = loop {
            if let crate::StateView::App(view) = app.view_state() {
                break view;
            }
            sessions.changed().await.unwrap();
        };
        let mut status = app_view.views.status.updates.clone();
        app_view
            .commands
            .dispatch(crate::AppCommand::Devices(crate::DeviceCommand::SyncNow))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(AppError::Unavailable(msg)) = &status.borrow_and_update().last_error {
                    assert!(msg.contains("syncing is unavailable"));
                    break;
                }
                status.changed().await.unwrap();
            }
        })
        .await
        .expect("offline SyncNow reports Unavailable");
    });
}
