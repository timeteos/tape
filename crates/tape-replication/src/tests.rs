use std::path::PathBuf;
use std::sync::Arc;

use tape_catalog::CatalogEngine;
use tape_core::{DeviceId, NodeId, OpId, TagId, TrackId, TrackRegistration, TrackSource};
use tape_import::import_path;
use tape_store::{BlobStore, CatalogStore, InMemoryStore};
use tempfile::tempdir;
use tokio::net::TcpListener;

use crate::discovery::pairing::{PairingIdentity, PairingServer, submit_pairing_code};
use crate::{DiscoveredPeer, PairingCode};
use crate::{Replicator, TcpJsonTransport, serve_tcp_listener};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[tokio::test]
async fn pairing_server_accepts_matching_code() {
    let identity_a = PairingIdentity {
        node_id: NodeId::from("node-a"),
        device_id: DeviceId::from("device-a"),
        device_name: "Device A".to_owned(),
    };
    let identity_b = PairingIdentity {
        node_id: NodeId::from("node-b"),
        device_id: DeviceId::from("device-b"),
        device_name: "Device B".to_owned(),
    };
    let server = PairingServer::start(identity_a.clone()).await.unwrap();
    let peer = DiscoveredPeer {
        node_id: identity_a.node_id.clone(),
        device_name: identity_a.device_name.clone(),
        address: server.address,
    };

    let paired = submit_pairing_code(peer, server.session.code.clone(), identity_b)
        .await
        .unwrap();

    assert_eq!(paired.node_id, NodeId::from("node-a"));
    assert_eq!(paired.device_id, DeviceId::from("device-a"));
    assert_eq!(paired.device_name, "Device A");
}

#[tokio::test]
async fn pairing_server_rejects_wrong_code() {
    let identity_a = PairingIdentity {
        node_id: NodeId::from("node-a"),
        device_id: DeviceId::from("device-a"),
        device_name: "Device A".to_owned(),
    };
    let identity_b = PairingIdentity {
        node_id: NodeId::from("node-b"),
        device_id: DeviceId::from("device-b"),
        device_name: "Device B".to_owned(),
    };
    let server = PairingServer::start(identity_a.clone()).await.unwrap();
    let peer = DiscoveredPeer {
        node_id: identity_a.node_id.clone(),
        device_name: identity_a.device_name.clone(),
        address: server.address,
    };

    let error = submit_pairing_code(peer, PairingCode("BADKEY".to_owned()), identity_b)
        .await
        .unwrap_err();

    assert_eq!(error.message, "invalid pairing code");
}

#[tokio::test]
async fn sync_once_transfers_tracks_to_the_peer() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let catalog_a = Arc::new(CatalogEngine::new("desktop-a", InMemoryStore::default()));
            let catalog_b = Arc::new(CatalogEngine::new("desktop-b", InMemoryStore::default()));
            catalog_a
                .register_track(TrackRegistration::minimal(
                    "track-a",
                    "blob-a",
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
                .store()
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
            let catalog_a = Arc::new(CatalogEngine::new("desktop-a", InMemoryStore::default()));
            let catalog_b = Arc::new(CatalogEngine::new("desktop-b", InMemoryStore::default()));

            catalog_a
                .register_track(TrackRegistration::minimal(
                    "track-a",
                    "blob-a",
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
                .store()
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
            let catalog_a = Arc::new(CatalogEngine::new("device-a", InMemoryStore::default()));
            let catalog_b = Arc::new(CatalogEngine::new("device-b", InMemoryStore::default()));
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
            .await
            .unwrap();
            import_path(
                &catalog_a,
                workspace_root().join(
                    "testdata/full_albums/Thylacine - Transsiberian/Thylacine - Transsiberian - 01 Introduction.mp3",
                ),
            )
            .await
            .unwrap();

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
                !catalog_b
                    .store()
                    .has_blob(&catalog_b.track(&dive_on_a).await.unwrap().unwrap().blob_id,)
                    .await
                    .unwrap()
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
            assert!(catalog_b.store().has_blob(&dive_on_b.blob_id).await.unwrap());
            let introduction_on_b = catalog_b
                .track(&introduction_on_a)
                .await
                .unwrap()
                .unwrap();
            assert!(
                !catalog_b
                    .store()
                    .has_blob(&introduction_on_b.blob_id)
                    .await
                    .unwrap()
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
            .await
            .unwrap();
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
                !catalog_a
                    .store()
                    .has_blob(&intro_on_a.blob_id)
                    .await
                    .unwrap()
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
            assert!(catalog_a.store().has_blob(&intro_on_a.blob_id).await.unwrap());

            server_a.abort();
            server_b.abort();
        })
        .await;
}
