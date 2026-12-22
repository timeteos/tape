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

/// A phone plugged into the computer again and again keeps the computer's
/// address on the network, and can still use the cable.
#[test]
fn cable_addresses_leave_before_network_addresses() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = runtime
        .block_on(ConfigStore::open(dir.path().join("config.db")))
        .unwrap();
    let own = Identity::generate().unwrap().key();
    let peer = PeerId::from("00000000000000aa");
    let network = |last: u8| SocketAddr::from(([192, 168, 1, last], 47474));
    let cable = |last: u8| SocketAddr::from(([169, 254, 99, last], 47474));

    let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
    peers.remember_address(&peer, network(1));
    for last in 1..=6 {
        peers.remember_address(&peer, cable(last));
    }
    assert_eq!(
        peers.addresses(&peer),
        [cable(6), cable(5), cable(4), network(1)]
    );

    for last in 2..=5 {
        peers.remember_address(&peer, network(last));
    }
    let full = [network(5), network(4), network(3), network(2)];
    assert_eq!(peers.addresses(&peer), full);

    // The cable may be the only link: its new address is kept.
    peers.remember_address(&peer, cable(7));
    assert_eq!(
        peers.addresses(&peer),
        [cable(7), network(5), network(4), network(3)]
    );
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
            state: crate::SyncState::LastSynced(Some(1_700_000_000_000)),
            reachability: crate::Reachability::Unreachable,
            last_synced_at_ms: Some(1_700_000_000_000),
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
fn this_device_comes_first_then_the_most_recently_synced() {
    let device = |name: &str, this_device: bool, at_ms: Option<u64>| DeviceViewModel {
        platform: None,
        id: name.into(),
        peer: name.into(),
        name: name.into(),
        this_device,
        sync: DeviceSyncViewModel {
            last_synced_at_ms: at_ms,
            ..Default::default()
        },
    };
    let mut devices = vec![
        device("never", false, None),
        device("old", false, Some(1_000)),
        device("self", true, None),
        device("recent", false, Some(2_000)),
        device("never again", false, None),
    ];
    crate::state::app::sort_devices(&mut devices);
    let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["self", "recent", "old", "never", "never again"]);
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

#[test]
fn a_duel_received_is_shown_and_one_decided_here_waits_for_the_next_round() {
    use tape_core::ops;
    let (laptop, phone) = (ops::DeviceId(1), ops::DeviceId(2));
    let commit = CatalogCommit {
        operations: [ops::Operation {
            id: ops::OpId::new(phone, 1),
            timestamp: ops::Timestamp(1),
            kind: ops::OperationKind::RecordDuel {
                left: ops::TrackId(ops::OpId::new(laptop, 1)),
                right: ops::TrackId(ops::OpId::new(laptop, 2)),
                outcome: tape_core::DuelOutcome::Left,
            },
        }]
        .into(),
    };
    let change = |own| {
        let mut change = Change::default();
        change.add(&commit, own);
        (change.local, change.remote)
    };
    assert_eq!(change(laptop), (false, true));
    assert_eq!(change(phone), (false, false));
}
