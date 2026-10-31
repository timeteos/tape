use std::path::PathBuf;
use std::sync::Arc;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, Catalog, CatalogConfig};
use tape_core::{DeviceId, NodeId, OpId, TagId, TrackId, TrackRegistration, TrackSource};
use tempfile::tempdir;
use tokio::net::TcpListener;

use crate::discovery::pairing::{PairingIdentity, PairingServer, submit_pairing_code};
use crate::{DiscoveredPeer, PairingCode};
use crate::{
    FetchBlob, MdnsDiscoveryConfig, PairedPeer, ReplicationManager, ReplicationManagerConfig,
    ReplicationTransport, Replicator, TcpJsonTransport, serve_tcp_listener,
};

/// The repository root, found by walking up from this crate until `testdata/`
/// appears, so the helper survives crates moving between folders.
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("testdata").is_dir())
        .expect("testdata/ not found above the crate")
        .to_path_buf()
}

async fn test_catalog(device_id: &str) -> Arc<Catalog> {
    let dir = tempdir().unwrap();
    let catalog = Catalog::create(CatalogConfig {
        db_path: dir.path().join("catalog.db"),
        device_id: device_id.into(),
        node_id: format!("{device_id}-node").into(),
        device_name: "Test Device".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    .unwrap();
    std::mem::forget(dir);
    Arc::new(catalog)
}

async fn has_blob(catalog: &Catalog, blob_id: &tape_core::BlobId) -> bool {
    catalog
        .blob_entry(blob_id)
        .await
        .unwrap()
        .is_some_and(|entry| entry.status == tape_catalog::BlobCacheStatus::Present)
}

#[tokio::test]
async fn database_fetch_rejects_a_stale_expected_size() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let catalog = test_catalog("database-size-server").await;
            let size_bytes = catalog.database_size_bytes().await.unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server =
                tokio::task::spawn_local(serve_tcp_listener(listener, catalog, "server-node"));
            let destination = tempdir().unwrap().path().join("catalog.db");

            let error = TcpJsonTransport::connect(address)
                .await
                .unwrap()
                .fetch_database(&destination, size_bytes + 1, |_, _| {})
                .await
                .unwrap_err();

            assert!(error.message.contains("database size changed"));
            assert!(!destination.exists());
            server.abort();
        })
        .await;
}

#[tokio::test]
async fn blob_fetch_rejects_an_incorrect_expected_size() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let catalog = test_catalog("blob-size-server").await;
            let blob_file = tempdir().unwrap();
            let blob_path = blob_file.path().join("blob.bin");
            std::fs::write(&blob_path, b"blob").unwrap();
            catalog
                .register_track(TrackRegistration::minimal(
                    "track",
                    "blob",
                    4,
                    "Track",
                    "artist",
                    "Artist",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
            catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: "blob".into(),
                    status: BlobCacheStatus::Present,
                    local_path: Some(blob_path),
                    size_bytes: Some(4),
                })
                .await
                .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server =
                tokio::task::spawn_local(serve_tcp_listener(listener, catalog, "server-node"));

            let error = TcpJsonTransport::connect(address)
                .await
                .unwrap()
                .fetch_blob(FetchBlob {
                    blob_id: "blob".into(),
                    size_bytes: 5,
                })
                .await
                .unwrap_err();

            assert!(error.message.contains("blob size mismatch"));
            server.abort();
        })
        .await;
}

async fn import_path(catalog: &Catalog, path: impl AsRef<std::path::Path>) {
    let plan = tape_import::scan_path(path).unwrap();
    for candidate in plan.tracks {
        catalog.register_track(candidate.track).await.unwrap();
        catalog
            .upsert_blob_entry(BlobCacheEntry {
                blob_id: candidate.blob.blob_id,
                status: BlobCacheStatus::Present,
                local_path: Some(candidate.blob.source_path),
                size_bytes: Some(candidate.blob.size_bytes),
            })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn pairing_server_accepts_matching_code() {
    let identity_a = PairingIdentity {
        node_id: NodeId::from("node-a"),
        device_id: DeviceId::from("device-a"),
        device_name: "Device A".to_owned(),
        replication_port: 4242,
        library: Some(crate::AdvertisedLibrary {
            library_id: "library-a".to_owned(),
            name: "Library A".to_owned(),
            origin_node_id: NodeId::from("node-a"),
            created_at_unix_ms: Some(42),
            database_size_bytes: 1024,
        }),
    };
    let identity_b = PairingIdentity {
        node_id: NodeId::from("node-b"),
        device_id: DeviceId::from("device-b"),
        device_name: "Device B".to_owned(),
        replication_port: 5252,
        library: None,
    };
    let server = PairingServer::start(identity_a.clone()).await.unwrap();
    let peer = DiscoveredPeer {
        node_id: identity_a.node_id.clone(),
        device_name: identity_a.device_name.clone(),
        address: server.address,
        service: crate::DiscoveredPeerService::Pairing,
        library: identity_a.library.clone(),
    };

    let paired = submit_pairing_code(peer, server.session.code.clone(), identity_b)
        .await
        .unwrap();

    assert_eq!(paired.node_id, NodeId::from("node-a"));
    assert_eq!(paired.device_id, DeviceId::from("device-a"));
    assert_eq!(paired.device_name, "Device A");
    assert_eq!(paired.pairing_address, server.address);
    assert_eq!(paired.replication_address.port(), 4242);
    assert!(paired.replication_address.ip().is_loopback());
    assert_eq!(paired.library.unwrap().name, "Library A");
}

#[tokio::test]
async fn pairing_server_rejects_wrong_code() {
    let identity_a = PairingIdentity {
        node_id: NodeId::from("node-a"),
        device_id: DeviceId::from("device-a"),
        device_name: "Device A".to_owned(),
        replication_port: 4242,
        library: None,
    };
    let identity_b = PairingIdentity {
        node_id: NodeId::from("node-b"),
        device_id: DeviceId::from("device-b"),
        device_name: "Device B".to_owned(),
        replication_port: 5252,
        library: None,
    };
    let server = PairingServer::start(identity_a.clone()).await.unwrap();
    let peer = DiscoveredPeer {
        node_id: identity_a.node_id.clone(),
        device_name: identity_a.device_name.clone(),
        address: server.address,
        service: crate::DiscoveredPeerService::Pairing,
        library: None,
    };

    let error = submit_pairing_code(peer, PairingCode("BADKEY".to_owned()), identity_b)
        .await
        .unwrap_err();

    assert_eq!(error.message, "invalid pairing code");
}

#[tokio::test]
async fn replication_manager_submits_pairing_code_without_local_replication_server() {
    let identity_a = PairingIdentity {
        node_id: NodeId::from("node-a"),
        device_id: DeviceId::from("device-a"),
        device_name: "Device A".to_owned(),
        replication_port: 4242,
        library: Some(crate::AdvertisedLibrary {
            library_id: "library-a".to_owned(),
            name: "Library A".to_owned(),
            origin_node_id: NodeId::from("node-a"),
            created_at_unix_ms: Some(42),
            database_size_bytes: 1024,
        }),
    };
    let server = PairingServer::start(identity_a.clone()).await.unwrap();
    let peer = DiscoveredPeer {
        node_id: identity_a.node_id.clone(),
        device_name: identity_a.device_name.clone(),
        address: server.address,
        service: crate::DiscoveredPeerService::Pairing,
        library: None,
    };
    let manager = ReplicationManager::with_config(ReplicationManagerConfig {
        local_node_id: NodeId::from("node-b"),
        device_id: DeviceId::from("device-b"),
        device_name: "Device B".to_owned(),
        mdns: MdnsDiscoveryConfig {
            enabled: false,
            ..MdnsDiscoveryConfig::default()
        },
    })
    .unwrap();

    let paired = manager
        .submit_pairing_code(peer, server.session.code.clone())
        .await
        .unwrap();

    assert_eq!(paired.node_id, NodeId::from("node-a"));
    assert_eq!(paired.replication_address.port(), 4242);
    assert_eq!(paired.library.unwrap().database_size_bytes, 1024);
}

#[tokio::test]
async fn replication_manager_sync_metadata_transfers_operations() {
    let catalog_a = test_catalog("desktop-a").await;
    let catalog_b = test_catalog("desktop-b").await;
    catalog_a
        .register_track(TrackRegistration::minimal(
            "track-a",
            "blob-a",
            1,
            "Track A",
            "artist-a",
            "Artist A",
            TrackSource::Missing,
        ))
        .await
        .unwrap();

    let manager_a = ReplicationManager::with_identity("node-a", "device-a", "Device A").unwrap();
    let manager_b = ReplicationManager::with_identity("node-b", "device-b", "Device B").unwrap();
    let _server_a = manager_a
        .start_replication_server(catalog_a.clone())
        .await
        .unwrap();
    let server_b = manager_b
        .start_replication_server(catalog_b.clone())
        .await
        .unwrap();

    let summary = manager_a
        .sync_metadata(
            &catalog_a,
            &PairedPeer {
                node_id: NodeId::from("node-b"),
                device_id: DeviceId::from("device-b"),
                device_name: "Device B".to_owned(),
                pairing_address: server_b.address,
                replication_address: server_b.address,
                library: None,
            },
        )
        .await
        .unwrap();

    assert_eq!(summary.peer_node_id, NodeId::from("node-b"));
    assert_eq!(summary.pushed_operations, 1);
    assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 1);
    assert_eq!(
        catalog_b
            .blob_metadata(&tape_core::BlobId::from("blob-a"))
            .await
            .unwrap()
            .unwrap()
            .size_bytes,
        1
    );
}

#[tokio::test]
async fn replication_manager_sync_metadata_reports_target_address_on_connect_failure() {
    let catalog = test_catalog("desktop-a").await;
    let manager = ReplicationManager::with_identity("node-a", "device-a", "Device A").unwrap();

    let error = manager
        .sync_metadata(
            &catalog,
            &PairedPeer {
                node_id: NodeId::from("node-b"),
                device_id: DeviceId::from("device-b"),
                device_name: "Device B".to_owned(),
                pairing_address: "127.0.0.1:9".parse().unwrap(),
                replication_address: "127.0.0.1:9".parse().unwrap(),
                library: None,
            },
        )
        .await
        .unwrap_err();

    assert!(error.message.contains("127.0.0.1:9"));
}

#[tokio::test]
async fn sync_once_transfers_tracks_to_the_peer() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let catalog_a = test_catalog("desktop-a").await;
            let catalog_b = test_catalog("desktop-b").await;
            catalog_a
                .register_track(TrackRegistration::minimal(
                    "track-a",
                    "blob-a",
                    1,
                    "Track A",
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server =
                tokio::task::spawn_local(serve_tcp_listener(listener, catalog_b.clone(), "node-b"));

            let transport = TcpJsonTransport::connect(address).await.unwrap();
            let mut replicator = Replicator::new("node-a", transport);
            let summary = replicator.sync_once(&catalog_a).await.unwrap();

            assert_eq!(summary.peer_node_id, NodeId::from("node-b"));
            assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 1);
            assert_eq!(
                catalog_b.list_tracks().await.unwrap()[0].title,
                "Track A".to_owned()
            );

            let peer_state = catalog_a
                .read_replication_state(&NodeId::from("node-b"))
                .await
                .unwrap()
                .unwrap();
            assert!(peer_state.last_error.is_none());

            server.abort();
        })
        .await;
}

#[tokio::test]
async fn sync_once_is_bidirectional() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let catalog_a = test_catalog("desktop-a").await;
            let catalog_b = test_catalog("desktop-b").await;

            catalog_a
                .register_track(TrackRegistration::minimal(
                    "track-a",
                    "blob-a",
                    1,
                    "Track A",
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
            catalog_b
                .register_track(TrackRegistration::minimal(
                    "track-b",
                    "blob-b",
                    1,
                    "Track B",
                    "artist-b",
                    "Artist B",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
            catalog_b
                .register_tag("tag-shared", "shared")
                .await
                .unwrap();
            catalog_b
                .add_tag_to_track("track-b", "tag-shared")
                .await
                .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server =
                tokio::task::spawn_local(serve_tcp_listener(listener, catalog_b.clone(), "node-b"));

            let transport = TcpJsonTransport::connect(address).await.unwrap();
            let mut replicator = Replicator::new("node-a", transport);
            let summary = replicator.sync_once(&catalog_a).await.unwrap();

            assert_eq!(summary.pushed_operations, 1);
            assert_eq!(summary.pulled_operations, 3);
            assert_eq!(catalog_a.list_tracks().await.unwrap().len(), 2);
            assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 2);
            let pulled_track = catalog_a
                .track(&TrackId::from("track-b"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(pulled_track.tags, vec![TagId::from("tag-shared")]);

            let peer_state_on_b = catalog_b
                .read_replication_state(&NodeId::from("node-a"))
                .await
                .unwrap()
                .unwrap();
            assert!(
                peer_state_on_b
                    .last_known_remote_clock
                    .contains(&OpId::new("desktop-a", 1))
            );

            server.abort();
        })
        .await;
}

#[tokio::test]
async fn tagged_blob_downloads_flow_between_a_and_b() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let tag_id = TagId::from("tag-to-download");
            let catalog_a = test_catalog("device-a").await;
            let catalog_b = test_catalog("device-b").await;
            let blob_root_a = tempdir().unwrap();
            let blob_root_b = tempdir().unwrap();

            catalog_a
                .register_tag(tag_id.clone(), "to-download")
                .await
                .unwrap();
            import_path(
                &catalog_a,
                workspace_root().join("testdata/simple_track/Pale Blue - Dive.mp3"),
            )
            .await;
            import_path(
                &catalog_a,
                workspace_root().join(
                    "testdata/full_albums/Thylacine - Transsiberian/Thylacine - Transsiberian - 01 Introduction.mp3",
                ),
            )
            .await;

            let tracks_on_a = catalog_a.list_tracks().await.unwrap();
            assert_eq!(tracks_on_a.len(), 2);
            let dive_on_a = tracks_on_a
                .iter()
                .find(|track| track.title == "Dive")
                .unwrap()
                .id
                .clone();
            let introduction_on_a = tracks_on_a
                .iter()
                .find(|track| track.title == "Introduction")
                .unwrap()
                .id
                .clone();
            catalog_a
                .add_tag_to_track(dive_on_a.clone(), tag_id.clone())
                .await
                .unwrap();

            let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address_a = listener_a.local_addr().unwrap();
            let server_a =
                tokio::task::spawn_local(serve_tcp_listener(listener_a, catalog_a.clone(), "node-a"));

            let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address_b = listener_b.local_addr().unwrap();
            let server_b =
                tokio::task::spawn_local(serve_tcp_listener(listener_b, catalog_b.clone(), "node-b"));

            let summary_b = {
                let mut sync_b_from_a =
                    Replicator::new("node-b", TcpJsonTransport::connect(address_a).await.unwrap());
                sync_b_from_a.sync_once(&catalog_b).await.unwrap()
            };
            assert_eq!(summary_b.pulled_operations, 4);
            assert_eq!(catalog_b.list_tracks().await.unwrap().len(), 2);
            assert!(
                !has_blob(
                    &catalog_b,
                    &catalog_b.track(&dive_on_a).await.unwrap().unwrap().blob_id
                )
                .await
            );

            let download_b_summary = {
                let mut download_b_from_a =
                    Replicator::new("node-b", TcpJsonTransport::connect(address_a).await.unwrap());
                download_b_from_a
                    .download_tracks_with_tag(&catalog_b, &tag_id, blob_root_b.path())
                    .await
                    .unwrap()
            };
            assert_eq!(download_b_summary.downloaded_tracks, 1);
            assert_eq!(download_b_summary.already_present_tracks, 0);
            assert_eq!(download_b_summary.missing_remote_blobs, 0);

            let dive_on_b = catalog_b.track(&dive_on_a).await.unwrap().unwrap();
            assert!(has_blob(&catalog_b, &dive_on_b.blob_id).await);
            let introduction_on_b = catalog_b
                .track(&introduction_on_a)
                .await
                .unwrap()
                .unwrap();
            assert!(
                !has_blob(&catalog_b, &introduction_on_b.blob_id).await
            );

            catalog_b
                .register_tag(tag_id.clone(), "to-download")
                .await
                .unwrap();
            import_path(
                &catalog_b,
                workspace_root().join(
                    "testdata/full_albums/Thylacine - Transsiberian/Thylacine - Transsiberian - 02 Train.mp3",
                ),
            )
            .await;
            let intro_on_b = catalog_b
                .list_tracks()
                .await
                .unwrap()
                .into_iter()
                .find(|track| track.title == "Train" && track.artist_name == "Thylacine")
                .unwrap()
                .id;
            catalog_b
                .add_tag_to_track(intro_on_b.clone(), tag_id.clone())
                .await
                .unwrap();

            let summary_a = {
                let mut sync_a_from_b =
                    Replicator::new("node-a", TcpJsonTransport::connect(address_b).await.unwrap());
                sync_a_from_b.sync_once(&catalog_a).await.unwrap()
            };
            assert!(summary_a.pulled_operations >= 2);
            assert_eq!(catalog_a.list_tracks().await.unwrap().len(), 3);

            let intro_on_a = catalog_a.track(&intro_on_b).await.unwrap().unwrap();
            assert!(
                !has_blob(&catalog_a, &intro_on_a.blob_id).await
            );

            let download_a_summary = {
                let mut download_a_from_b =
                    Replicator::new("node-a", TcpJsonTransport::connect(address_b).await.unwrap());
                download_a_from_b
                    .download_tracks_with_tag(&catalog_a, &tag_id, blob_root_a.path())
                    .await
                    .unwrap()
            };
            assert_eq!(download_a_summary.downloaded_tracks, 1);
            assert_eq!(download_a_summary.already_present_tracks, 1);
            assert_eq!(download_a_summary.missing_remote_blobs, 0);
            assert!(has_blob(&catalog_a, &intro_on_a.blob_id).await);

            server_a.abort();
            server_b.abort();
        })
        .await;
}
