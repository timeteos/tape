use crate::AlbumDownloadStatus;
use std::collections::BTreeMap;
use std::net::Ipv6Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tape_catalog::{AddTag, Catalog, CatalogConfig};
use tape_core::tracklist::{At as TracklistAt, TrackListPosition};
use tape_core::{
    ArtistId, BlobId, ConnectionEvent, ConnectionPurpose, DeviceId, PeerConnectionSnapshot,
    PeerConnectionState, TagId, Track, TrackId, TrackRegistration, TrackSource,
};
use tape_playback::{DummyAudioBackend, PlaybackEngine, PlaybackSnapshot, PlaybackStatus};
use tape_replication::{
    BlobPayload, ConnectionService, DiscoveredPeer, DiscoveredPeerService, DiscoveryEvent,
    HelloRequest, MdnsDiscoveryConfig, PairedPeer, PairingIdentity, PairingServer, PeerHello,
    ProgressSink, PullOperations, PullOperationsResponse, PushOperations, PushOperationsAck,
    ReplicationError, ReplicationFuture, ReplicationManager, ReplicationManagerConfig,
    RustBlobTransferService, RustConnectionService, RustMetadataSyncService, serve_tcp_listener,
};
use tape_storage::{NativeTapeStorage, TapeStorageConfig};
use tempfile::{TempDir, tempdir};
use tokio::net::TcpListener;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};

use crate::api::AppCommand;
use crate::app::TapeAppInner;
use crate::controllers::{
    AppController, DirtyView, LIBRARY_TRACK_BUFFER_LEN, LIBRARY_TRACK_PUBLISH_LEN, TrackKey,
    TrackMetadata, build_track_lookup, build_tracklist_from_view, find_sidecar_artwork_path,
    tracklist_entry_kind,
};
use crate::runtime::{AppRuntime, RuntimeState};
use crate::*;

struct TestControllerHarness {
    _tempdir: TempDir,
    runtime: Runtime,
    controller: AppController,
    player_rx: watch::Receiver<Option<PlayerViewModel>>,
    library_rx: watch::Receiver<LibraryViewModel>,
    tracklist_rx: watch::Receiver<TracklistViewModel>,
    search_rx: watch::Receiver<SearchBarViewModel>,
    tags_rx: watch::Receiver<TagsViewModel>,
    status_rx: watch::Receiver<StatusViewModel>,
    replication_rx: watch::Receiver<ReplicationViewModel>,
    library_info_rx: watch::Receiver<LibraryInfoViewModel>,
}

impl TestControllerHarness {
    fn new() -> Self {
        Self::new_with_connection(|replication| {
            Arc::new(RustConnectionService::new(
                replication,
                "test-node",
                DeviceId::from("test-device"),
            ))
        })
    }

    fn new_with_connection(
        build_connection: impl FnOnce(Arc<ReplicationManager>) -> Arc<dyn ConnectionService>,
    ) -> Self {
        let tempdir = tempdir().unwrap();
        let db_path = tempdir.path().join("test.db");
        let artwork_cache_dir = tempdir.path().join("artwork");
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let catalog = Arc::new(
            runtime
                .block_on(Catalog::open(CatalogConfig {
                    db_path: db_path.clone(),
                    device_id: DeviceId::from("test-device"),
                    node_id: "test-node".into(),
                    device_name: "Test Device".to_owned(),
                    library_name: "Test Library".to_owned(),
                }))
                .unwrap(),
        );
        let playback = Arc::new(PlaybackEngine::with_backend(
            catalog.clone(),
            DummyAudioBackend::default(),
        ));
        let replication = Arc::new(
            ReplicationManager::with_config(ReplicationManagerConfig {
                local_node_id: "test-node".into(),
                device_id: DeviceId::from("test-device"),
                device_name: "Test Device".to_owned(),
                mdns: MdnsDiscoveryConfig {
                    enabled: false,
                    ..Default::default()
                },
            })
            .unwrap(),
        );
        let connection = build_connection(replication.clone());
        let sync_engine = Arc::new(RustMetadataSyncService::new(
            catalog.clone(),
            connection.clone(),
        ));
        let storage = Arc::new(
            runtime
                .block_on(NativeTapeStorage::open(TapeStorageConfig {
                    registry_db_path: tempdir.path().join("device.db"),
                    initial_library_label: "Test Library".to_owned(),
                    initial_catalog_db_path: db_path.clone(),
                    blob_root: tempdir.path().join("files"),
                    artwork_cache_dir,
                    database_staging_dir: None,
                }))
                .unwrap(),
        );
        let blob_transfer = Arc::new(RustBlobTransferService::new(
            catalog.clone(),
            replication.clone(),
            storage.clone(),
            connection.clone(),
        ));
        let replication_server = runtime
            .block_on(replication.start_replication_server(catalog.clone()))
            .unwrap();
        let playback_events = playback.subscribe_events();
        let (commands_tx, commands_rx) = mpsc::unbounded_channel();
        let app_runtime = AppRuntime::app(commands_tx, LibraryInfoViewModel::default());
        let app_state = match app_runtime.state.current() {
            RuntimeState::App(app_state) => app_state,
            _ => panic!("expected app runtime state"),
        };
        let app_nodes = app_state.nodes.clone();
        let player_view_rx = app_nodes.player.view_node().updates;
        let library_view_rx = app_nodes.library.view_node().updates;
        let tracklist_view_rx = app_nodes.tracklist.view_node().updates;
        let search_view_rx = app_nodes.search.view_node().updates;
        let tags_view_rx = app_nodes.tags.view_node().updates;
        let status_view_rx = app_state.status.view_node().updates;
        let replication_view_rx = app_state.replication.view_node().updates;
        let library_info_view_rx = app_nodes.library_info.view_node().updates;

        let controller = runtime
            .block_on(AppController::bootstrap(
                catalog.clone(),
                catalog,
                playback,
                blob_transfer,
                connection,
                sync_engine,
                replication,
                replication_server,
                storage,
                playback_events,
                commands_rx,
                app_runtime.publishers(),
                "test-device".to_owned(),
                "test-device-id".to_owned(),
                "Test Library".to_owned(),
            ))
            .unwrap();

        Self {
            _tempdir: tempdir,
            runtime,
            controller,
            player_rx: player_view_rx,
            library_rx: library_view_rx,
            tracklist_rx: tracklist_view_rx,
            search_rx: search_view_rx,
            tags_rx: tags_view_rx,
            status_rx: status_view_rx,
            replication_rx: replication_view_rx,
            library_info_rx: library_info_view_rx,
        }
    }

    fn clear_updates(&mut self) {
        let _ = self.player_rx.borrow_and_update();
        let _ = self.library_rx.borrow_and_update();
        let _ = self.tracklist_rx.borrow_and_update();
        let _ = self.search_rx.borrow_and_update();
        let _ = self.tags_rx.borrow_and_update();
        let _ = self.status_rx.borrow_and_update();
        let _ = self.replication_rx.borrow_and_update();
        let _ = self.library_info_rx.borrow_and_update();
    }
}

struct FailingDatabaseFetchConnection {
    manager: Arc<ReplicationManager>,
    events: broadcast::Sender<ConnectionEvent>,
    snapshots: Mutex<BTreeMap<PeerId, PeerConnectionSnapshot>>,
    message: String,
}

impl FailingDatabaseFetchConnection {
    fn new(manager: Arc<ReplicationManager>, message: impl Into<String>) -> Self {
        let (events, _) = broadcast::channel(16);
        Self {
            manager,
            events,
            snapshots: Mutex::new(BTreeMap::new()),
            message: message.into(),
        }
    }

    fn snapshot(
        peer: &PairedPeer,
        state: PeerConnectionState,
        last_error: Option<String>,
    ) -> PeerConnectionSnapshot {
        PeerConnectionSnapshot {
            peer_id: PeerId::from(peer.node_id.0.clone()),
            node_id: peer.node_id.clone(),
            device_name: peer.device_name.clone(),
            state,
            last_checked_at_unix_ms: Some(test_unix_ms()),
            last_success_at_unix_ms: if state == PeerConnectionState::Available {
                Some(test_unix_ms())
            } else {
                None
            },
            last_error,
        }
    }

    fn store_and_emit(&self, snapshot: PeerConnectionSnapshot) {
        self.snapshots
            .lock()
            .unwrap()
            .insert(snapshot.peer_id.clone(), snapshot.clone());
        let _ = self.events.send(ConnectionEvent::PeerStatus(snapshot));
    }
}

impl ConnectionService for FailingDatabaseFetchConnection {
    fn subscribe(&self) -> broadcast::Receiver<ConnectionEvent> {
        self.events.subscribe()
    }

    fn status<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Option<PeerConnectionSnapshot>> {
        Box::pin(async move { self.snapshots.lock().unwrap().get(&peer_id).cloned() })
    }

    fn register_peer<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.store_and_emit(Self::snapshot(&peer, PeerConnectionState::Unknown, None));
            Ok(())
        })
    }

    fn unregister_peer<'a>(
        &'a self,
        peer_id: PeerId,
    ) -> ReplicationFuture<'a, Result<(), ReplicationError>> {
        Box::pin(async move {
            self.snapshots.lock().unwrap().remove(&peer_id);
            Ok(())
        })
    }

    fn probe<'a>(
        &'a self,
        peer: PairedPeer,
    ) -> ReplicationFuture<'a, Result<PeerConnectionSnapshot, ReplicationError>> {
        Box::pin(async move {
            let snapshot = Self::snapshot(&peer, PeerConnectionState::Available, None);
            self.store_and_emit(snapshot.clone());
            Ok(snapshot)
        })
    }

    fn hello<'a>(
        &'a self,
        _peer: PairedPeer,
        _request: HelloRequest,
        _purpose: ConnectionPurpose,
    ) -> ReplicationFuture<'a, Result<PeerHello, ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(
                "hello not implemented in test connection",
            ))
        })
    }

    fn push_operations<'a>(
        &'a self,
        _peer: PairedPeer,
        _request: PushOperations,
    ) -> ReplicationFuture<'a, Result<PushOperationsAck, ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(
                "push_operations not implemented in test connection",
            ))
        })
    }

    fn pull_operations<'a>(
        &'a self,
        _peer: PairedPeer,
        _request: PullOperations,
    ) -> ReplicationFuture<'a, Result<PullOperationsResponse, ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(
                "pull_operations not implemented in test connection",
            ))
        })
    }

    fn fetch_database<'a>(
        &'a self,
        peer: PairedPeer,
        _destination: PathBuf,
        _progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<u64, ReplicationError>> {
        Box::pin(async move {
            let peer_id = PeerId::from(peer.node_id.0.clone());
            let _ = self.events.send(ConnectionEvent::RequestStarted {
                peer_id: peer_id.clone(),
                purpose: ConnectionPurpose::InitialDatabaseFetch,
            });
            self.store_and_emit(Self::snapshot(&peer, PeerConnectionState::Connecting, None));

            let message = self.message.clone();
            let _ = self.events.send(ConnectionEvent::RequestFailed {
                peer_id,
                purpose: ConnectionPurpose::InitialDatabaseFetch,
                message: message.clone(),
            });
            self.store_and_emit(Self::snapshot(
                &peer,
                PeerConnectionState::Offline,
                Some(message.clone()),
            ));
            Err(ReplicationError::new(message))
        })
    }

    fn fetch_blob<'a>(
        &'a self,
        _peer: PairedPeer,
        _blob_id: BlobId,
        _blob_root: PathBuf,
        _progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(
                "fetch_blob not implemented in test connection",
            ))
        })
    }

    fn fetch_track_artwork<'a>(
        &'a self,
        _peer: PairedPeer,
        _track_id: TrackId,
        _blob_root: PathBuf,
        _progress: ProgressSink,
    ) -> ReplicationFuture<'a, Result<BlobPayload, ReplicationError>> {
        Box::pin(async move {
            Err(ReplicationError::new(
                "fetch_track_artwork not implemented in test connection",
            ))
        })
    }

    fn replication_manager(&self) -> Arc<ReplicationManager> {
        self.manager.clone()
    }
}

fn test_unix_ms() -> i64 {
    1_700_000_000_000
}

fn track_index(tracks: &[Track]) -> (Vec<TrackMetadata>, BTreeMap<TrackId, TrackKey>) {
    build_track_lookup(tracks)
}

fn key_for_id(track_keys_by_id: &BTreeMap<TrackId, TrackKey>, id: &str) -> TrackKey {
    track_keys_by_id.get(&TrackId::from(id)).copied().unwrap()
}

fn id_for_key(track_catalog: &[TrackMetadata], key: TrackKey) -> TrackId {
    track_catalog[key.0].id.clone()
}

fn test_track(
    id: &str,
    title: &str,
    artist_id: &str,
    artist_name: &str,
    album_id: Option<&str>,
    album_title: Option<&str>,
) -> Track {
    Track {
        id: TrackId::from(id),
        blob_id: BlobId::from(format!("blob-{id}")),
        title: title.to_owned(),
        album_id: album_id.map(Into::into),
        album_title: album_title.map(str::to_owned),
        artist_id: ArtistId::from(artist_id),
        artist_name: artist_name.to_owned(),
        track_number: None,
        disc_number: None,
        release_year: None,
        duration_seconds: Some(180),
        tags: Vec::new(),
        source: TrackSource::Missing,
        cover_art: None,
        listen_count: 0,
        listening_seconds: 0,
    }
}

fn test_track_row(id: &str, title: &str, album: &str, artist: &str) -> TrackRowViewModel {
    TrackRowViewModel {
        id: TrackId::from(id),
        title: title.to_owned(),
        album: album.to_owned(),
        artist: artist.to_owned(),
        duration_label: "03:00".to_owned(),
        disc_number: None,
        track_number: None,
        availability: TrackAvailability::ReadyLocal,
        tags: Vec::new(),
        is_selected: false,
        is_current: false,
    }
}

fn test_album_row(
    album_id: Option<&str>,
    album_title: &str,
    artist_name: &str,
    track_count: usize,
) -> AlbumViewModel {
    AlbumViewModel {
        album_id: album_id.map(Into::into),
        album_title: album_title.to_owned(),
        artist_name: artist_name.to_owned(),
        artwork_path: None,
        track_count,
        track_ids: Vec::new(),
        download_status: AlbumDownloadStatus::Downloaded,
    }
}

fn test_artist_row(
    artist_id: &str,
    artist_name: &str,
    album_count: usize,
    track_count: usize,
) -> ArtistViewModel {
    ArtistViewModel {
        artist_id: ArtistId::from(artist_id),
        artist_name: artist_name.to_owned(),
        album_count,
        track_count,
    }
}

struct RemotePeerFixture {
    discovered_peer: DiscoveredPeer,
    pairing_code: String,
    _pairing_server: PairingServer,
    _replication_server: tokio::task::JoinHandle<Result<(), ReplicationError>>,
}

fn spawn_remote_peer_with_track(
    runtime: &Runtime,
    track_id: &str,
    title: &str,
) -> RemotePeerFixture {
    runtime.block_on(async move {
        let catalog_dir = tempdir().unwrap();
        let catalog = Arc::new(
            Catalog::open(CatalogConfig {
                db_path: catalog_dir.path().join("remote.db"),
                device_id: "remote-device".into(),
                node_id: "remote-node".into(),
                device_name: "Remote Test Device".to_owned(),
                library_name: "Remote Test Library".to_owned(),
            })
            .await
            .unwrap(),
        );
        std::mem::forget(catalog_dir);
        catalog
            .register_track(tape_core::TrackRegistration::minimal(
                track_id,
                format!("blob-{track_id}"),
                title,
                "remote-artist",
                "Remote Artist",
                TrackSource::Missing,
            ))
            .await
            .unwrap();

        let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await.unwrap();
        let replication_address = listener.local_addr().unwrap();
        let replication_server = tokio::spawn(serve_tcp_listener(listener, catalog, "remote-node"));
        let pairing_server = PairingServer::start(PairingIdentity {
            node_id: "remote-node".into(),
            device_id: "remote-device".into(),
            device_name: "Remote Tape".to_owned(),
            replication_port: replication_address.port(),
            library: None,
        })
        .await
        .unwrap();

        RemotePeerFixture {
            discovered_peer: DiscoveredPeer {
                node_id: "remote-node".into(),
                device_name: "Remote Tape".to_owned(),
                address: pairing_server.address,
                service: DiscoveredPeerService::Pairing,
                library: None,
            },
            pairing_code: pairing_server.session.code.0.clone(),
            _pairing_server: pairing_server,
            _replication_server: replication_server,
        }
    })
}

fn unused_loopback_port(runtime: &Runtime) -> u16 {
    runtime.block_on(async {
        let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await.unwrap();
        listener.local_addr().unwrap().port()
    })
}

#[test]
fn non_shuffle_track_view_keeps_tracks_above_selection_in_history() {
    let tracks = vec![
        test_track("a", "A", "artist-1", "Artist 1", None, None),
        test_track("b", "B", "artist-1", "Artist 1", None, None),
        test_track("c", "C", "artist-2", "Artist 2", None, None),
    ];
    let (track_catalog, track_keys_by_id) = track_index(&tracks);

    let mut tracklist = build_tracklist_from_view(
        &tracks,
        &track_keys_by_id,
        &TrackId::from("b"),
        &LibraryViewQuery {
            group_by: LibraryGroupBy::Track,
            ..LibraryViewQuery::default()
        },
        false,
    )
    .unwrap();

    assert_eq!(
        tracklist.current(),
        Some(key_for_id(&track_keys_by_id, "b"))
    );
    assert_eq!(tracklist.current_flat_index(), Some(1));
    assert_eq!(
        tracklist
            .previous()
            .map(|key| id_for_key(&track_catalog, key)),
        Some(TrackId::from("a"))
    );
    assert_eq!(
        tracklist.next().map(|key| id_for_key(&track_catalog, key)),
        Some(TrackId::from("b"))
    );
    assert_eq!(
        tracklist.next().map(|key| id_for_key(&track_catalog, key)),
        Some(TrackId::from("c"))
    );
}

#[test]
fn album_group_limits_tracklist_to_clicked_album() {
    let tracks = vec![
        test_track(
            "a1",
            "A1",
            "artist-1",
            "Artist 1",
            Some("album-a"),
            Some("Album A"),
        ),
        test_track(
            "a2",
            "A2",
            "artist-1",
            "Artist 1",
            Some("album-a"),
            Some("Album A"),
        ),
        test_track(
            "b1",
            "B1",
            "artist-1",
            "Artist 1",
            Some("album-b"),
            Some("Album B"),
        ),
    ];
    let (track_catalog, track_keys_by_id) = track_index(&tracks);

    let mut tracklist = build_tracklist_from_view(
        &tracks,
        &track_keys_by_id,
        &TrackId::from("a1"),
        &LibraryViewQuery {
            group_by: LibraryGroupBy::Album,
            ..LibraryViewQuery::default()
        },
        false,
    )
    .unwrap();

    assert_eq!(
        tracklist.current(),
        Some(key_for_id(&track_keys_by_id, "a1"))
    );
    assert_eq!(tracklist.previous(), None);
    assert_eq!(
        tracklist.next().map(|key| id_for_key(&track_catalog, key)),
        Some(TrackId::from("a2"))
    );
    assert_eq!(tracklist.next(), None);
}

#[test]
fn shuffle_keeps_clicked_track_first() {
    let tracks = vec![
        test_track("a", "A", "artist-1", "Artist 1", None, None),
        test_track("b", "B", "artist-1", "Artist 1", None, None),
        test_track("c", "C", "artist-1", "Artist 1", None, None),
    ];
    let (track_catalog, track_keys_by_id) = track_index(&tracks);

    let tracklist = build_tracklist_from_view(
        &tracks,
        &track_keys_by_id,
        &TrackId::from("b"),
        &LibraryViewQuery {
            group_by: LibraryGroupBy::Track,
            ..LibraryViewQuery::default()
        },
        true,
    )
    .unwrap();

    let preview = tracklist.preview(0, 4);
    let ids = preview
        .iter()
        .map(|entry| id_for_key(&track_catalog, entry.track))
        .collect::<Vec<_>>();

    assert_eq!(
        tracklist.current(),
        Some(key_for_id(&track_keys_by_id, "b"))
    );
    assert_eq!(ids.first().cloned(), Some(TrackId::from("b")));
    assert_eq!(ids.len(), 3);
    assert!(ids.contains(&TrackId::from("a")));
    assert!(ids.contains(&TrackId::from("b")));
    assert!(ids.contains(&TrackId::from("c")));
}

#[test]
fn preview_marks_current_and_provides_click_targets() {
    let tracks = vec![
        test_track("a", "A", "artist-1", "Artist 1", None, None),
        test_track("b", "B", "artist-1", "Artist 1", None, None),
        test_track("c", "C", "artist-1", "Artist 1", None, None),
    ];
    let (track_catalog, track_keys_by_id) = track_index(&tracks);

    let mut tracklist = build_tracklist_from_view(
        &tracks,
        &track_keys_by_id,
        &TrackId::from("b"),
        &LibraryViewQuery {
            group_by: LibraryGroupBy::Track,
            ..LibraryViewQuery::default()
        },
        false,
    )
    .unwrap();
    tracklist.add_later(key_for_id(&track_keys_by_id, "a"));

    let preview = tracklist.preview(0, 5);
    assert_eq!(preview.len(), 4);
    assert_eq!(
        id_for_key(&track_catalog, preview[0].track),
        TrackId::from("a")
    );
    assert_eq!(
        preview[0].position,
        Some(TrackListPosition {
            at: TracklistAt::History,
            index: 0
        })
    );
    assert_eq!(
        tracklist_entry_kind(preview[0].position),
        TracklistEntryKind::History
    );
    assert_eq!(preview[1].position, None);
    assert_eq!(
        tracklist_entry_kind(preview[1].position),
        TracklistEntryKind::Current
    );
    assert_eq!(
        id_for_key(&track_catalog, preview[2].track),
        TrackId::from("a")
    );
    assert_eq!(
        preview[2].position,
        Some(TrackListPosition {
            at: TracklistAt::Added,
            index: 0
        })
    );
    assert_eq!(
        tracklist_entry_kind(preview[2].position),
        TracklistEntryKind::Manual
    );
    assert_eq!(
        id_for_key(&track_catalog, preview[3].track),
        TrackId::from("c")
    );
    assert_eq!(
        preview[3].position,
        Some(TrackListPosition {
            at: TracklistAt::Generated,
            index: 0
        })
    );
    assert_eq!(
        tracklist_entry_kind(preview[3].position),
        TracklistEntryKind::Generated
    );
}

#[test]
fn tracklist_entry_view_model_derives_current_from_kind() {
    let current = TracklistEntryViewModel {
        id: TrackId::from("a"),
        title: "A".to_owned(),
        artist: "Artist 1".to_owned(),
        kind: TracklistEntryKind::Current,
        position: None,
    };
    let queued = TracklistEntryViewModel {
        id: TrackId::from("b"),
        title: "B".to_owned(),
        artist: "Artist 1".to_owned(),
        kind: TracklistEntryKind::Manual,
        position: Some(TrackListPosition {
            at: TracklistAt::Added,
            index: 0,
        }),
    };

    assert!(current.is_current());
    assert!(!queued.is_current());
}

#[test]
fn library_view_model_builds_track_data_for_track_group() {
    let mut harness = TestControllerHarness::new();
    let selected = TrackId::from("track-1");
    let current = TrackId::from("track-2");
    harness.controller.state.library_query.group_by = LibraryGroupBy::Track;
    harness.controller.state.selected_track_id = Some(selected.clone());
    harness.controller.state.playback_snapshot = PlaybackSnapshot {
        selected_track_id: Some(current.clone()),
        ..PlaybackSnapshot::default()
    };
    harness.controller.state.library_rows = vec![
        test_track_row("track-1", "Alpha", "Album A", "Artist A"),
        test_track_row("track-2", "Beta", "Album B", "Artist B"),
    ];

    let view = harness.controller.build_library_view_model();

    assert_eq!(view.selected_track_id, Some(selected));
    assert_eq!(
        view.header.groups,
        [
            Group::Track { selected: true },
            Group::Album { selected: false },
            Group::Artist { selected: false },
        ]
    );

    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.total_count, 2);
    assert_eq!(data.visible_range, 0..2);
    assert_eq!(data.rows.len(), 2);
    assert!(data.rows[0].is_selected);
    assert!(!data.rows[0].is_current);
    assert!(!data.rows[1].is_selected);
    assert!(data.rows[1].is_current);
    assert_eq!(data.sort_attribute, TrackSortAttribute::Artist);
    assert!(data.sort_ascending);
}

#[test]
fn library_view_model_distinguishes_empty_catalog_from_empty_results() {
    let mut harness = TestControllerHarness::new();

    let empty_view = harness.controller.build_library_view_model();
    let LibraryData::Track(empty_data) = empty_view.data else {
        panic!("expected track data for an empty library");
    };
    assert_eq!(empty_data.total_count, 0);
    assert!(empty_data.rows.is_empty());

    harness.controller.state.track_catalog = vec![TrackMetadata {
        id: TrackId::from("track-1"),
        title: "Alpha".to_owned(),
        artist: "Artist A".to_owned(),
    }];
    harness.controller.state.library_query.group_by = LibraryGroupBy::Track;

    let filtered_view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = filtered_view.data else {
        panic!("expected empty track results for a non-empty catalog");
    };
    assert_eq!(data.total_count, 0);
    assert!(data.rows.is_empty());
}

#[test]
fn library_track_projection_publishes_bounded_window() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..1500 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness.controller.refresh_library_rows().await.unwrap();
    });

    assert_eq!(
        harness.controller.state.library_track_buffer.total_count,
        1500
    );
    assert_eq!(
        harness.controller.state.library_track_buffer.row_count(),
        LIBRARY_TRACK_PUBLISH_LEN * 2
    );
    assert!(
        harness.controller.state.library_track_buffer.row_count()
            <= LIBRARY_TRACK_BUFFER_LEN.max(LIBRARY_TRACK_PUBLISH_LEN * 2)
    );

    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.total_count, 1500);
    assert_eq!(data.visible_range, 0..128);
    assert_eq!(data.rows.len(), 128);
    assert_eq!(data.rows[0].title, "Track 0000");
}

#[test]
fn library_track_projection_reuses_buffer_for_nearby_ranges() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..3000 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness
            .controller
            .set_library_track_visible_range(1200..1240)
            .await
            .unwrap();
    });

    let loaded_pages = harness.controller.state.library_track_buffer.page_ranges();
    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.visible_range, 1152..1280);
    assert_eq!(data.rows.len(), 128);
    assert_eq!(data.rows[0].title, "Track 1152");

    harness.runtime.block_on(async {
        harness
            .controller
            .set_library_track_visible_range(1230..1270)
            .await
            .unwrap();
    });
    assert_eq!(
        harness.controller.state.library_track_buffer.page_ranges(),
        loaded_pages
    );

    harness.runtime.block_on(async {
        harness
            .controller
            .set_library_track_visible_range(2900..2920)
            .await
            .unwrap();
    });
    assert_ne!(
        harness.controller.state.library_track_buffer.page_ranges(),
        loaded_pages
    );
}

#[test]
fn library_track_projection_uses_read_ahead_pages_at_publish_boundary() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..355 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness
            .controller
            .set_library_track_visible_range(106..128)
            .await
            .unwrap();
    });

    assert_eq!(
        harness.controller.state.library_track_buffer.page_ranges(),
        vec![0..128, 128..256]
    );

    harness.runtime.block_on(async {
        harness
            .controller
            .set_library_track_visible_range(107..129)
            .await
            .unwrap();
    });

    assert_eq!(
        harness.controller.state.library_track_buffer.page_ranges(),
        vec![0..128, 128..256]
    );
    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.visible_range, 1..129);
    assert_eq!(data.rows.len(), 128);
    assert_eq!(data.rows[127].title, "Track 0128");
}

#[test]
fn library_track_projection_publish_range_covers_requested_viewport() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..355 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness
            .controller
            .set_library_track_visible_range(252..273)
            .await
            .unwrap();
    });

    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };

    assert!(data.visible_range.start <= 252);
    assert!(data.visible_range.end >= 273);
    assert_eq!(data.visible_range, 145..273);
    assert_eq!(data.rows.len(), 128);
    assert_eq!(data.rows[107].title, "Track 0252");
    assert_eq!(data.rows[127].title, "Track 0272");
}

#[test]
fn library_track_projection_publish_range_expands_for_large_viewport() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..400 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness
            .controller
            .set_library_track_visible_range(120..290)
            .await
            .unwrap();
    });

    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };

    assert_eq!(data.visible_range, 120..290);
    assert_eq!(data.rows.len(), 170);
    assert_eq!(data.rows[0].title, "Track 0120");
    assert_eq!(data.rows[169].title, "Track 0289");
}

#[test]
fn library_track_projection_search_and_sort_reset_window() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        for index in 0..300 {
            harness
                .controller
                .import_catalog
                .register_track(TrackRegistration::minimal(
                    format!("track-{index:04}"),
                    format!("blob-track-{index:04}"),
                    format!("Track {index:04}"),
                    "artist-a",
                    "Artist A",
                    TrackSource::Missing,
                ))
                .await
                .unwrap();
        }

        harness
            .controller
            .set_library_track_visible_range(240..260)
            .await
            .unwrap();
    });

    harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::SetSearchQuery("Track 0299".to_owned())),
    );
    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.total_count, 1);
    assert_eq!(data.visible_range, 0..1);
    assert_eq!(data.rows[0].title, "Track 0299");

    harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::SetSearchQuery(String::new())),
    );
    harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::ToggleSort(TrackSortAttribute::Title)),
    );
    harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::ToggleSort(TrackSortAttribute::Title)),
    );
    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.visible_range, 0..128);
    assert_eq!(data.rows[0].title, "Track 0299");
}

#[test]
fn library_view_model_builds_album_and_album_detail_data() {
    let mut harness = TestControllerHarness::new();
    harness.controller.state.library_query.group_by = LibraryGroupBy::Album;
    harness.controller.state.album_sort_attribute = AlbumSortAttribute::Name;
    harness.controller.state.album_sort_ascending = false;
    let mut late_track = test_track_row("track-2", "Beta", "Album B", "Artist B");
    late_track.disc_number = Some(1);
    late_track.track_number = Some(2);
    let mut first_track = test_track_row("track-3", "Gamma", "Album B", "Artist B");
    first_track.disc_number = Some(1);
    first_track.track_number = Some(1);
    let mut other_album = test_track_row("track-1", "Alpha", "Album A", "Artist A");
    other_album.disc_number = Some(1);
    other_album.track_number = Some(7);
    harness.controller.state.library_rows = vec![other_album, late_track, first_track];
    harness.controller.state.album_rows = vec![
        test_album_row(Some("album-a"), "Album A", "Artist A", 1),
        test_album_row(Some("album-b"), "Album B", "Artist B", 2),
    ];

    let album_view = harness.controller.build_library_view_model();
    let LibraryData::Album(data) = album_view.data else {
        panic!("expected album data");
    };
    assert_eq!(data.total_count, 2);
    assert_eq!(data.visible_range, 0..2);
    assert_eq!(data.rows, harness.controller.state.album_rows);
    assert_eq!(data.sort_attribute, AlbumSortAttribute::Name);
    assert!(!data.sort_ascending);

    harness.controller.state.selected_album_id = Some("album-b".into());
    let detail_view = harness.controller.build_library_view_model();
    let LibraryData::AlbumDetail(detail) = detail_view.data else {
        panic!("expected album detail data");
    };
    assert_eq!(detail.album_id, Some("album-b".into()));
    assert_eq!(
        detail.album,
        Some(test_album_row(Some("album-b"), "Album B", "Artist B", 2))
    );
    assert_eq!(detail.tracks.len(), 2);
    assert_eq!(
        detail
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>(),
        vec![TrackId::from("track-3"), TrackId::from("track-2")]
    );
}

#[test]
fn library_view_model_builds_artist_data_for_artist_group() {
    let mut harness = TestControllerHarness::new();
    harness.controller.state.library_query.group_by = LibraryGroupBy::Artist;
    harness.controller.state.artist_rows = vec![
        test_artist_row("artist-a", "Artist A", 2, 10),
        test_artist_row("artist-b", "Artist B", 1, 4),
    ];

    let view = harness.controller.build_library_view_model();

    assert_eq!(
        view.header.groups,
        [
            Group::Track { selected: false },
            Group::Album { selected: false },
            Group::Artist { selected: true },
        ]
    );

    let LibraryData::Artist(data) = view.data else {
        panic!("expected artist data");
    };
    assert_eq!(data.total_count, 2);
    assert_eq!(data.visible_range, 0..2);
    assert_eq!(data.rows, harness.controller.state.artist_rows);
}

#[test]
fn library_view_model_builds_artist_detail_with_albums_and_loose_tracks() {
    let mut harness = TestControllerHarness::new();
    harness.controller.state.library_query.group_by = LibraryGroupBy::Artist;
    harness.controller.state.selected_artist_id = Some("artist-a".into());
    harness.controller.state.artist_rows = vec![test_artist_row("artist-a", "Artist A", 1, 2)];
    harness.controller.state.album_rows =
        vec![test_album_row(Some("album-a"), "Album A", "Artist A", 1)];
    harness.controller.state.library_tracks = vec![
        test_track(
            "album-track",
            "Album Track",
            "artist-a",
            "Artist A",
            Some("album-a"),
            Some("Album A"),
        ),
        test_track(
            "loose-track",
            "Loose Track",
            "artist-a",
            "Artist A",
            None,
            None,
        ),
    ];
    let mut album_row = test_track_row("album-track", "Album Track", "Album A", "Artist A");
    album_row.disc_number = Some(1);
    album_row.track_number = Some(1);
    let loose_row = test_track_row("loose-track", "Loose Track", "-", "Artist A");
    harness.controller.state.library_rows = vec![loose_row, album_row];

    let view = harness.controller.build_library_view_model();

    let LibraryData::ArtistDetail(detail) = view.data else {
        panic!("expected artist detail data");
    };
    assert_eq!(detail.artist_id, Some("artist-a".into()));
    assert_eq!(
        detail.artist,
        Some(test_artist_row("artist-a", "Artist A", 1, 2))
    );
    assert_eq!(detail.sections.albums.len(), 1);
    assert_eq!(detail.sections.albums[0].album.album_title, "Album A");
    assert_eq!(
        detail.sections.albums[0]
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>(),
        vec![TrackId::from("album-track")]
    );
    assert_eq!(
        detail
            .sections
            .loose_tracks
            .iter()
            .map(|track| track.id.clone())
            .collect::<Vec<_>>(),
        vec![TrackId::from("loose-track")]
    );
}

#[test]
fn publish_if_changed_only_republishes_dirty_surfaces() {
    let mut harness = TestControllerHarness::new();
    harness.clear_updates();
    harness.controller.state.library_rows =
        vec![test_track_row("track-1", "Alpha", "Album A", "Artist A")];
    harness.controller.state.library_query.search_query = "alpha".to_owned();

    harness
        .controller
        .publish_if_changed(DirtyView::library().with_search());

    assert!(harness.library_rx.has_changed().unwrap());
    assert!(harness.search_rx.has_changed().unwrap());
    assert!(!harness.player_rx.has_changed().unwrap());
    assert!(!harness.tracklist_rx.has_changed().unwrap());
    assert!(!harness.tags_rx.has_changed().unwrap());
    assert!(!harness.status_rx.has_changed().unwrap());
    assert!(!harness.replication_rx.has_changed().unwrap());

    let library = harness.library_rx.borrow_and_update().clone();
    let search = harness.search_rx.borrow_and_update().clone();
    assert_eq!(search.query, "alpha");
    let LibraryData::Track(data) = library.data else {
        panic!("expected track data");
    };
    assert_eq!(data.total_count, 1);
    assert_eq!(data.rows[0].title, "Alpha");
}

#[test]
fn publish_if_changed_skips_dirty_surfaces_when_view_is_unchanged() {
    let mut harness = TestControllerHarness::new();
    harness.clear_updates();

    harness
        .controller
        .publish_if_changed(DirtyView::library().with_search().with_status());

    assert!(!harness.library_rx.has_changed().unwrap());
    assert!(!harness.search_rx.has_changed().unwrap());
    assert!(!harness.status_rx.has_changed().unwrap());
    assert!(!harness.player_rx.has_changed().unwrap());
    assert!(!harness.tracklist_rx.has_changed().unwrap());
    assert!(!harness.tags_rx.has_changed().unwrap());
    assert!(!harness.replication_rx.has_changed().unwrap());
}

#[test]
fn select_track_command_only_marks_library_dirty() {
    let mut harness = TestControllerHarness::new();

    let dirty = harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::SelectTrack(TrackId::from("track-1"))),
    );

    assert_eq!(dirty, DirtyView::library());
}

#[test]
fn tag_commands_update_track_rows_and_tags_view() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        harness
            .controller
            .import_catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-track-1",
                "Alpha",
                "artist-a",
                "Artist A",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
        harness
            .controller
            .import_catalog
            .add_tag(AddTag {
                tag_id: TagId::from("tag-favorite"),
                name: "Favorite".to_owned(),
            })
            .await
            .unwrap();
    });

    let dirty = harness.runtime.block_on(harness.controller.handle_command(
        AppCommand::ToggleTrackTag {
            track_id: TrackId::from("track-1"),
            tag_id: TagId::from("tag-favorite"),
        },
    ));

    assert_eq!(dirty, DirtyView::library().with_tags());
    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.rows[0].tags, vec![TagId::from("tag-favorite")]);

    let tags = harness.controller.build_tags_view_model();
    assert_eq!(tags.tags.len(), 1);
    assert_eq!(tags.tags[0].id, TagId::from("tag-favorite"));
    assert_eq!(tags.tags[0].last_used, 2);
    assert_eq!(tags.tags[0].track_count, 1);

    harness.runtime.block_on(
        harness
            .controller
            .handle_command(AppCommand::ToggleTrackTag {
                track_id: TrackId::from("track-1"),
                tag_id: TagId::from("tag-favorite"),
            }),
    );

    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert!(data.rows[0].tags.is_empty());
    let tags = harness.controller.build_tags_view_model();
    assert_eq!(tags.tags[0].last_used, 2);
    assert_eq!(tags.tags[0].track_count, 0);
}

#[test]
fn create_tag_for_track_registers_and_assigns_tag() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(async {
        harness
            .controller
            .import_catalog
            .register_track(TrackRegistration::minimal(
                "track-1",
                "blob-track-1",
                "Alpha",
                "artist-a",
                "Artist A",
                TrackSource::Missing,
            ))
            .await
            .unwrap();
    });

    let dirty =
        harness
            .runtime
            .block_on(harness.controller.handle_command(AppCommand::CreateTag {
                name: "Road Trip".to_owned(),
                track_id: Some(TrackId::from("track-1")),
            }));

    assert_eq!(dirty, DirtyView::library().with_tags());
    let tags = harness.controller.build_tags_view_model();
    assert_eq!(tags.tags.len(), 1);
    assert_eq!(tags.tags[0].name, "Road Trip");
    assert_eq!(tags.tags[0].last_used, 2);

    let view = harness.controller.build_library_view_model();
    let LibraryData::Track(data) = view.data else {
        panic!("expected track data");
    };
    assert_eq!(data.rows[0].tags, vec![tags.tags[0].id.clone()]);
}

#[test]
fn tape_app_view_composes_current_surface_snapshots() {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    let (commands, _commands_rx) = mpsc::unbounded_channel();
    let player = Some(PlayerViewModel {
        track_id: Some(TrackId::from("track-1")),
        title: "Alpha".to_owned(),
        artist: "Artist A".to_owned(),
        album: None,
        status: PlaybackStatus::Playing,
        position_ms: 123,
        duration_ms: Some(456),
        artwork_path: None,
    });
    let library = LibraryViewModel {
        header: crate::controllers::build_library_header(LibraryGroupBy::Artist),
        selected_track_id: Some(TrackId::from("track-1")),
        data: LibraryData::Artist(ArtistData {
            total_count: 1,
            visible_range: 0..1,
            rows: vec![test_artist_row("artist-a", "Artist A", 1, 1)],
        }),
    };
    let tracklist = TracklistViewModel {
        total_count: 1,
        visible_range: 0..1,
        rows: vec![TracklistEntryViewModel {
            id: TrackId::from("track-1"),
            title: "Alpha".to_owned(),
            artist: "Artist A".to_owned(),
            kind: TracklistEntryKind::Current,
            position: None,
        }],
    };
    let search = SearchBarViewModel {
        query: "alpha".to_owned(),
    };
    let tags = TagsViewModel::default();
    let status = StatusViewModel {
        last_error: Some("boom".to_owned()),
    };
    let replication = ReplicationViewModel {
        connect: ConnectLibraryViewModel {
            phase: ConnectLibraryPhase::Scanning,
            message: Some("Scanning".to_owned()),
            ..ConnectLibraryViewModel::default()
        },
        ..ReplicationViewModel::default()
    };
    let library_info = LibraryInfoViewModel {
        library_name: "Test Library".to_owned(),
        database_path: "/tmp/test.db".into(),
        files_path: "/tmp/files".into(),
        ..LibraryInfoViewModel::default()
    };
    let mut expected_library_info = library_info.clone();
    expected_library_info.last_error = status.last_error.clone();
    expected_library_info.replication = replication.clone();
    let home = AppViewModel {
        player: player.clone(),
        library: library.clone(),
        tracklist: tracklist.clone(),
        search: search.clone(),
        tags: tags.clone(),
        library_info: expected_library_info.clone(),
    };
    let app_runtime = AppRuntime::app(commands, LibraryInfoViewModel::default());
    let RuntimeState::App(app_state) = app_runtime.state.current() else {
        panic!("expected app runtime state");
    };
    app_state.nodes.player.publish(player.clone());
    app_state.nodes.library.publish(library.clone());
    app_state.nodes.tracklist.publish(tracklist.clone());
    app_state.nodes.search.publish(search.clone());
    app_state.nodes.tags.publish(tags.clone());
    app_state.status.publish(status.clone());
    app_state.replication.publish(replication.clone());
    app_state.nodes.library_info.publish(library_info.clone());
    app_state.nodes.root.publish(home);

    let app = TapeApp {
        inner: Arc::new(TapeAppInner {
            config: TapeAppConfig::new("test-device", "/tmp/test.db"),
            _runtime: runtime,
            app: app_runtime,
        }),
    };

    let crate::AppState::App(view) = app.state() else {
        panic!("expected full app view");
    };
    let view = view.views.root.view;

    assert_eq!(view.player, player);
    assert_eq!(view.library, library);
    assert_eq!(view.tracklist, tracklist);
    assert_eq!(view.search, search);
    assert_eq!(view.tags, tags);
    assert_eq!(view.library_info, expected_library_info);
}

#[test]
fn tape_app_starts_empty_when_device_has_no_configured_library() {
    let tempdir = tempdir().unwrap();
    let config = TapeAppConfig::new("test-device", tempdir.path().join("library.db"));
    let app = TapeApp::open_with_audio_backend(config, DummyAudioBackend::default()).unwrap();

    let view = app.state();
    match view {
        AppState::Setup(_) => {} // expected
        _ => panic!("expected Setup"),
    }
}

#[test]
fn stale_setup_command_sender_rejects_after_mode_change() {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    let (commands, mut command_rx) = mpsc::unbounded_channel();
    let app_runtime =
        AppRuntime::setup(commands, "Test Device".to_owned(), "test-device".to_owned());
    let app = TapeApp {
        inner: Arc::new(TapeAppInner {
            config: TapeAppConfig::new("test-device", "/tmp/test.db"),
            _runtime: runtime,
            app: app_runtime,
        }),
    };

    let AppState::Setup(setup) = app.state() else {
        panic!("expected setup state");
    };

    app.inner
        .app
        .publishers()
        .enter_app(LibraryInfoViewModel::default());
    let error = setup
        .commands
        .dispatch(crate::SetupCommand::StartLibraryDiscovery)
        .unwrap_err();

    assert_eq!(
        error.message,
        "command is no longer valid for the active app mode"
    );
    assert!(command_rx.try_recv().is_err());
}

#[test]
fn start_library_discovery_publishes_replication_surface_only() {
    let mut harness = TestControllerHarness::new();
    harness.clear_updates();

    let dirty = harness.runtime.block_on(
        harness
            .controller
            .handle_setup_command(SetupCommand::StartLibraryDiscovery),
    );
    harness.controller.publish_if_changed(dirty);

    assert_eq!(dirty, DirtyView::replication());
    assert!(harness.replication_rx.has_changed().unwrap());
    assert!(!harness.library_rx.has_changed().unwrap());
    assert!(!harness.player_rx.has_changed().unwrap());

    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.connect.phase, ConnectLibraryPhase::Scanning);
    assert_eq!(replication.connect.peer, None);
    assert_eq!(replication.active_tasks.len(), 1);
    assert_eq!(
        replication.active_tasks[0].kind,
        ReplicationTaskKind::Discover
    );
    assert_eq!(
        replication.active_tasks[0].state,
        ReplicationTaskState::Running
    );
}

#[test]
fn stop_library_discovery_resets_connect_view() {
    let mut harness = TestControllerHarness::new();
    harness.runtime.block_on(
        harness
            .controller
            .handle_setup_command(SetupCommand::StartLibraryDiscovery),
    );
    harness.clear_updates();

    let dirty = harness.runtime.block_on(
        harness
            .controller
            .handle_setup_command(SetupCommand::StopLibraryDiscovery),
    );
    harness.controller.publish_if_changed(dirty);

    assert_eq!(dirty, DirtyView::replication());
    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.connect, ConnectLibraryViewModel::default());
    assert!(replication.active_tasks.is_empty());
}

#[test]
fn submit_pairing_code_rejects_invalid_code_in_app_layer() {
    let mut harness = TestControllerHarness::new();

    let dirty = harness.runtime.block_on(
        harness
            .controller
            .handle_setup_command(SetupCommand::SubmitPairingCode("abc".to_owned())),
    );

    assert_eq!(dirty, DirtyView::replication().with_status());
    let replication = harness.controller.build_replication_view_model();
    assert_eq!(replication.connect.phase, ConnectLibraryPhase::Failed);
    assert_eq!(
        replication.connect.message.as_deref(),
        Some("The key must contain 6 uppercase alphanumeric characters.")
    );
}

#[test]
fn submit_pairing_code_runs_metadata_sync_and_refreshes_views() {
    let mut harness = TestControllerHarness::new();
    let remote = spawn_remote_peer_with_track(&harness.runtime, "remote-track", "Remote Track");

    let _ = harness
        .runtime
        .block_on(harness.controller.handle_replication_event(
            crate::controllers::ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerFound(
                remote.discovered_peer,
            )),
        ));
    harness.controller.state.last_error = Some("stale error".to_owned());
    harness.clear_updates();

    let dirty = harness.runtime.block_on(
        harness
            .controller
            .handle_setup_command(SetupCommand::SubmitPairingCode(remote.pairing_code)),
    );
    harness.controller.publish_if_changed(dirty);

    assert!(dirty.contains(View::Library));
    assert!(dirty.contains(View::LibraryInfo));
    assert!(dirty.contains(View::Replication));
    assert!(dirty.contains(View::Tracklist));
    assert!(dirty.contains(View::Status));

    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.connect.phase, ConnectLibraryPhase::Connected);
    assert!(
        replication
            .connect
            .message
            .as_deref()
            .unwrap()
            .starts_with("Library imported from peer")
    );
    assert_eq!(replication.peers.len(), 1);
    assert_eq!(replication.peers[0].status, PeerStatus::Available);
    assert!(replication.peers[0].last_sync_started_at_unix_ms.is_some());

    let library = harness.library_rx.borrow_and_update().clone();
    let LibraryData::Track(data) = library.data else {
        panic!("expected track library view");
    };
    assert_eq!(data.total_count, 1);
    assert_eq!(data.rows[0].title, "Remote Track");
    assert!(harness.library_info_rx.has_changed().unwrap());
    assert!(!harness.library_info_rx.borrow_and_update().is_main_node);
    assert_eq!(harness.status_rx.borrow_and_update().last_error, None);
}

#[test]
fn submit_pairing_code_marks_failed_when_metadata_sync_fails() {
    let mut harness = TestControllerHarness::new();
    let replication_port = unused_loopback_port(&harness.runtime);
    let pairing_server = harness
        .runtime
        .block_on(async {
            PairingServer::start(PairingIdentity {
                node_id: "remote-node".into(),
                device_id: "remote-device".into(),
                device_name: "Remote Tape".to_owned(),
                replication_port,
                library: None,
            })
            .await
        })
        .unwrap();

    let _ = harness
        .runtime
        .block_on(harness.controller.handle_replication_event(
            crate::controllers::ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerFound(
                DiscoveredPeer {
                    node_id: "remote-node".into(),
                    device_name: "Remote Tape".to_owned(),
                    address: pairing_server.address,
                    service: DiscoveredPeerService::Pairing,
                    library: None,
                },
            )),
        ));

    let dirty = harness
        .runtime
        .block_on(
            harness
                .controller
                .handle_setup_command(SetupCommand::SubmitPairingCode(
                    pairing_server.session.code.0.clone(),
                )),
        );
    harness.controller.publish_if_changed(dirty);

    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.connect.phase, ConnectLibraryPhase::Failed);
    assert_eq!(replication.peers.len(), 1);
    assert_eq!(replication.peers[0].status, PeerStatus::Error);
    assert!(replication.last_error.is_some());
    assert!(harness.status_rx.borrow_and_update().last_error.is_some());
}

#[test]
fn submit_pairing_code_marks_failed_when_connection_fetch_fails() {
    let mut harness = TestControllerHarness::new_with_connection(|replication| {
        Arc::new(FailingDatabaseFetchConnection::new(
            replication,
            "simulated database fetch drop after pairing",
        ))
    });
    let replication_port = unused_loopback_port(&harness.runtime);
    let pairing_server = harness
        .runtime
        .block_on(async {
            PairingServer::start(PairingIdentity {
                node_id: "remote-node".into(),
                device_id: "remote-device".into(),
                device_name: "Remote Tape".to_owned(),
                replication_port,
                library: None,
            })
            .await
        })
        .unwrap();

    let _ = harness
        .runtime
        .block_on(harness.controller.handle_replication_event(
            crate::controllers::ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerFound(
                DiscoveredPeer {
                    node_id: "remote-node".into(),
                    device_name: "Remote Tape".to_owned(),
                    address: pairing_server.address,
                    service: DiscoveredPeerService::Pairing,
                    library: None,
                },
            )),
        ));

    let dirty = harness
        .runtime
        .block_on(
            harness
                .controller
                .handle_setup_command(SetupCommand::SubmitPairingCode(
                    pairing_server.session.code.0.clone(),
                )),
        );
    harness.controller.publish_if_changed(dirty);

    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.connect.phase, ConnectLibraryPhase::Failed);
    assert_eq!(
        replication.connect.message.as_deref(),
        Some("simulated database fetch drop after pairing")
    );
    assert_eq!(replication.peers.len(), 1);
    assert_eq!(replication.peers[0].status, PeerStatus::Error);
    assert_eq!(
        replication.peers[0].last_error.as_deref(),
        Some("simulated database fetch drop after pairing")
    );
    assert_eq!(
        harness.status_rx.borrow_and_update().last_error.as_deref(),
        Some("simulated database fetch drop after pairing")
    );
}

#[test]
fn connection_failure_event_projects_peer_offline_immediately() {
    let mut harness = TestControllerHarness::new();
    let peer_id = PeerId::from("remote-node");

    let dirty = harness
        .runtime
        .block_on(harness.controller.handle_replication_event(
            crate::controllers::ReplicationControllerEvent::Connection(
                ConnectionEvent::PeerStatus(PeerConnectionSnapshot {
                    peer_id: peer_id.clone(),
                    node_id: "remote-node".into(),
                    device_name: "Remote Tape".to_owned(),
                    state: PeerConnectionState::Available,
                    last_checked_at_unix_ms: Some(test_unix_ms()),
                    last_success_at_unix_ms: Some(test_unix_ms()),
                    last_error: None,
                }),
            ),
        ));
    assert!(dirty.contains(View::Replication));

    let dirty = harness
        .runtime
        .block_on(harness.controller.handle_replication_event(
            crate::controllers::ReplicationControllerEvent::Connection(
                ConnectionEvent::RequestFailed {
                    peer_id: peer_id.clone(),
                    purpose: ConnectionPurpose::InitialDatabaseFetch,
                    message: "simulated read timeout on flaky link".to_owned(),
                },
            ),
        ));
    harness.controller.publish_if_changed(dirty);

    let replication = harness.replication_rx.borrow_and_update().clone();
    assert_eq!(replication.peers.len(), 1);
    assert_eq!(replication.peers[0].peer_id, peer_id);
    assert_eq!(replication.peers[0].status, PeerStatus::Offline);
    assert_eq!(
        replication.peers[0].last_error.as_deref(),
        Some("simulated read timeout on flaky link")
    );
    assert_eq!(
        replication.last_error.as_deref(),
        Some("simulated read timeout on flaky link")
    );
}

#[test]
fn sidecar_artwork_lookup_is_case_insensitive() {
    let directory = tempdir().unwrap();
    let audio_path = directory.path().join("track.mp3");
    let artwork_path = directory.path().join("Cover.JPEG");

    std::fs::write(&audio_path, b"not-a-real-audio-file").unwrap();
    std::fs::write(&artwork_path, b"not-a-real-image-file").unwrap();

    assert_eq!(find_sidecar_artwork_path(&audio_path), Some(artwork_path));
}
