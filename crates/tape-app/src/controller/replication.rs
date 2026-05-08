use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_catalog::{BlobCacheStatus, KnownPeer};
use tape_core::Track;

use tape_replication::{
    DiscoveredPeer, DiscoveredPeerService, DiscoveryEvent, PairedPeer, PairingCode,
};

use crate::{
    AllowConnectPhase, AppError, ConnectLibraryPhase, DiscoveredPeerViewModel,
    PeerConnectionSnapshot, PeerConnectionState, PeerId, PeerStatus, ReplicationTaskKind,
    ReplicationTaskState, ReplicationTaskViewModel,
};

use super::{AppController, DirtyViews, ReplicationControllerEvent};
use crate::controller::artwork::cached_track_artwork_path;

impl AppController {
    pub(crate) async fn restore_known_peers_from_catalog(&mut self) -> Result<(), AppError> {
        let library_info = self.catalog.library_info().await?;
        self.state.is_main_node = library_info.main_node_id == self.catalog.node_id().clone();
        self.library_name = library_info.library_name;
        self.state.paired_peers.clear();
        self.state.replication.peers.clear();

        for peer in self.catalog.known_peers().await? {
            self.restore_known_peer_from_catalog(peer);
        }
        self.register_paired_peers_with_connection().await?;

        Ok(())
    }

    async fn register_paired_peers_with_connection(&self) -> Result<(), AppError> {
        let library_info = self.catalog.library_info().await?;
        for (peer_id, peer) in &self.state.paired_peers {
            if !self.state.is_main_node && peer.node_id == library_info.main_node_id {
                self.connection.register_peer(peer.clone()).await?;
            } else {
                self.connection.unregister_peer(peer_id.clone()).await?;
            }
        }
        Ok(())
    }

    fn restore_known_peer_from_catalog(&mut self, peer: KnownPeer) {
        let peer_id = PeerId::from(peer.node_id.0.clone());
        let replication_address = peer
            .last_replication_address
            .as_deref()
            .and_then(|address| address.parse::<SocketAddr>().ok());

        if let Some(replication_address) = replication_address {
            let pairing_address = peer
                .last_pairing_address
                .as_deref()
                .and_then(|address| address.parse::<SocketAddr>().ok())
                .unwrap_or(replication_address);

            let paired_peer = PairedPeer {
                node_id: peer.node_id.clone(),
                device_id: peer.device_id.clone(),
                device_name: peer.last_device_name.clone(),
                pairing_address,
                replication_address,
            };

            self.state
                .paired_peers
                .insert(peer_id.clone(), paired_peer.clone());
            self.upsert_peer(&paired_peer, PeerStatus::Offline);
        } else if !self
            .state
            .replication
            .peers
            .iter()
            .any(|view| view.peer_id == peer_id)
        {
            self.state.replication.peers.push(crate::PeerViewModel {
                peer_id: peer_id.clone(),
                node_id: peer.node_id.clone(),
                device_name: peer.last_device_name.clone(),
                status: PeerStatus::Offline,
                last_seen_unix_ms: peer.last_seen_at_ms,
                last_sync_started_at_unix_ms: None,
                last_sync_finished_at_unix_ms: peer.last_reachable_at_ms,
                last_error: peer.last_error.clone(),
            });
        }

        if let Some(view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|view| view.peer_id == peer_id)
        {
            view.node_id = peer.node_id;
            view.device_name = peer.last_device_name;
            view.status = PeerStatus::Offline;
            view.last_seen_unix_ms = peer.last_seen_at_ms;
            view.last_sync_finished_at_unix_ms = peer.last_reachable_at_ms;
            view.last_error = peer.last_error;
        }
    }

    pub(crate) async fn start_missing_album_artwork_downloads(&mut self) -> Result<(), AppError> {
        if self.state.is_main_node {
            return Ok(());
        }

        let Some((peer_id, peer)) =
            self.state
                .paired_peers
                .iter()
                .find(|(peer_id, _)| {
                    self.state.replication.peers.iter().any(|view| {
                        &view.peer_id == *peer_id && view.status == PeerStatus::Available
                    })
                })
                .map(|(peer_id, peer)| (peer_id.clone(), peer.clone()))
        else {
            return Ok(());
        };

        let mut missing_artwork_track_ids = Vec::new();

        for track in self.catalog.list_tracks().await? {
            if !self.has_local_track_artwork(&track).await?
                && !missing_artwork_track_ids.contains(&track.id)
            {
                missing_artwork_track_ids.push(track.id);
            }
        }

        if missing_artwork_track_ids.is_empty() {
            return Ok(());
        }

        if self.state.replication.active_tasks.iter().any(|task| {
            task.id == "download-album-artwork" && task.state == ReplicationTaskState::Running
        }) {
            return Ok(());
        }

        let artwork_count = missing_artwork_track_ids.len();
        self.upsert_task(
            "download-album-artwork",
            ReplicationTaskKind::DownloadTracks,
            ReplicationTaskState::Running,
            Some(peer_id.clone()),
            Some(format!("Downloading artwork for {artwork_count} album(s)")),
        );

        let catalog = self.catalog.clone();
        let replication = self.replication.clone();
        let blob_root = self.storage.blob_root();
        let events = self.replication_events_tx.clone();
        tokio::spawn(async move {
            let result = replication
                .download_track_artwork(&catalog, &peer, missing_artwork_track_ids, &blob_root)
                .await;

            let _ = events
                .send(ReplicationControllerEvent::DownloadAlbumArtworkFinished { peer_id, result });
        });

        Ok(())
    }

    async fn has_local_track_artwork(&self, track: &Track) -> Result<bool, AppError> {
        if let Some(blob_id) = &track.cover_art {
            if self
                .catalog
                .blob_entry(blob_id)
                .await?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.as_ref().is_some_and(|path| path.exists())
                })
            {
                return Ok(true);
            }
        }

        let artwork_cache_dir = self.storage.artwork_cache_dir();
        Ok(cached_track_artwork_path(&track.blob_id, &artwork_cache_dir).is_some())
    }

    pub(crate) async fn start_library_discovery(&mut self) -> Result<(), AppError> {
        self.restore_known_peers_from_catalog().await?;
        eprintln!("[tape-app] starting library discovery");
        self.stop_library_discovery_task();
        let mut discovery = self.replication.discover_peers().await?;
        let events = self.replication_events_tx.clone();
        self.library_discovery_task = Some(tokio::spawn(async move {
            while let Some(event) = discovery.next_event().await {
                if events
                    .send(ReplicationControllerEvent::Discovery(event))
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.state.replication.connect.phase = ConnectLibraryPhase::Scanning;
        self.state.discovered_pairing_peer = None;
        self.state.replication.connect.peer = None;
        self.state.replication.connect.message =
            Some("Scanning the local network for a running Tape app...".to_owned());
        self.state.replication.last_error = None;
        self.state
            .replication
            .active_tasks
            .retain(|task| task.kind != ReplicationTaskKind::Discover);
        self.state
            .replication
            .active_tasks
            .push(ReplicationTaskViewModel {
                id: "library-discovery".to_owned(),
                kind: ReplicationTaskKind::Discover,
                state: ReplicationTaskState::Running,
                peer_id: None,
                progress: None,
                message: Some("Scanning local network".to_owned()),
            });
        Ok(())
    }

    pub(crate) fn stop_library_discovery(&mut self) {
        eprintln!("[tape-app] stopping library discovery");
        self.stop_library_discovery_task();
        self.state.discovered_pairing_peer = None;
        self.state.replication.connect = Default::default();
        self.state.replication.active_tasks.retain(|task| {
            task.kind != ReplicationTaskKind::Discover
                || task.state != ReplicationTaskState::Running
        });
    }

    pub(crate) async fn handle_replication_event(
        &mut self,
        event: ReplicationControllerEvent,
    ) -> DirtyViews {
        match event {
            ReplicationControllerEvent::Connection(event) => {
                return self.handle_connection_event(event).await;
            }
            ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerFound(peer)) => {
                eprintln!(
                    "[tape-app] library discovery found peer {} {} at {} ({:?})",
                    peer.node_id.0, peer.device_name, peer.address, peer.service
                );

                match peer.service {
                    DiscoveredPeerService::Pairing => {
                        self.state.discovered_pairing_peer = Some(peer.clone());
                        self.state.replication.connect.phase = ConnectLibraryPhase::PeerFound;
                        self.state.replication.connect.peer = Some(DiscoveredPeerViewModel {
                            node_id: peer.node_id,
                            device_name: peer.device_name,
                            address: peer.address.to_string(),
                        });
                        self.state.replication.connect.message =
                            Some("A Tape app was found on the local network.".to_owned());
                    }
                    DiscoveredPeerService::Replication => {
                        self.refresh_discovered_replication_peer(peer).await;
                    }
                }

                DirtyViews::replication().with_status()
            }
            ReplicationControllerEvent::Discovery(DiscoveryEvent::PeerLost(node_id)) => {
                eprintln!("[tape-app] library discovery lost peer {}", node_id.0);
                if self
                    .state
                    .replication
                    .connect
                    .peer
                    .as_ref()
                    .is_some_and(|peer| peer.node_id == node_id)
                {
                    self.state.replication.connect.phase = ConnectLibraryPhase::Scanning;
                    self.state.discovered_pairing_peer = None;
                    self.state.replication.connect.peer = None;
                    self.state.replication.connect.message =
                        Some("The discovered Tape app disappeared. Scanning again...".to_owned());
                }
                DirtyViews::replication()
            }
            ReplicationControllerEvent::DownloadTracksFinished {
                peer_id,
                track_ids,
                result,
            } => {
                let mut dirty = DirtyViews::replication()
                    .with_library()
                    .with_library_info()
                    .with_tracklist()
                    .with_status();

                match result {
                    Ok(summary) => {
                        if let Some(peer) = self
                            .state
                            .replication
                            .peers
                            .iter_mut()
                            .find(|peer| peer.peer_id == peer_id)
                        {
                            peer.status = PeerStatus::Available;
                            peer.last_sync_finished_at_unix_ms = Some(unix_time_ms());
                            peer.last_error = None;
                        }

                        for task in self
                            .state
                            .replication
                            .active_tasks
                            .iter_mut()
                            .filter(|task| {
                                task.kind == ReplicationTaskKind::DownloadTracks
                                    && task.peer_id.as_ref() == Some(&peer_id)
                                    && task.state == ReplicationTaskState::Running
                            })
                        {
                            task.state = ReplicationTaskState::Completed;
                            task.progress = Some(crate::ReplicationProgress {
                                completed: track_ids.len(),
                                total: Some(track_ids.len()),
                            });
                            task.message = Some(format!(
                                "Downloaded {} track(s), {} already present, {} missing on the main node",
                                summary.downloaded_tracks,
                                summary.already_present_tracks,
                                summary.missing_remote_blobs
                            ));
                        }

                        self.state.last_error = None;
                        self.state.replication.last_error = None;
                    }
                    Err(error) => {
                        if let Some(peer) = self
                            .state
                            .replication
                            .peers
                            .iter_mut()
                            .find(|peer| peer.peer_id == peer_id)
                        {
                            peer.status = PeerStatus::Error;
                            peer.last_sync_finished_at_unix_ms = Some(unix_time_ms());
                            peer.last_error = Some(error.message.clone());
                        }

                        for task in self
                            .state
                            .replication
                            .active_tasks
                            .iter_mut()
                            .filter(|task| {
                                task.kind == ReplicationTaskKind::DownloadTracks
                                    && task.peer_id.as_ref() == Some(&peer_id)
                                    && task.state == ReplicationTaskState::Running
                            })
                        {
                            task.state = ReplicationTaskState::Failed;
                            task.message = Some(error.message.clone());
                        }

                        self.state.last_error = Some(error.message.clone());
                        self.state.replication.last_error = Some(error.message);
                    }
                }

                let refresh_result = self.refresh_after_metadata_sync().await;
                if self.capture_result(refresh_result) {
                    dirty = dirty.with_status();
                }

                dirty
            }
            ReplicationControllerEvent::DownloadAlbumArtworkFinished { peer_id, result } => {
                let mut dirty = DirtyViews::replication()
                    .with_library()
                    .with_library_info()
                    .with_status();

                match result {
                    Ok(summary) => {
                        if let Some(peer) = self
                            .state
                            .replication
                            .peers
                            .iter_mut()
                            .find(|peer| peer.peer_id == peer_id)
                        {
                            peer.status = PeerStatus::Available;
                            peer.last_sync_finished_at_unix_ms = Some(unix_time_ms());
                            peer.last_error = None;
                        }

                        for task in self
                            .state
                            .replication
                            .active_tasks
                            .iter_mut()
                            .filter(|task| {
                                task.id == "download-album-artwork"
                                    && task.peer_id.as_ref() == Some(&peer_id)
                                    && task.state == ReplicationTaskState::Running
                            })
                        {
                            task.state = ReplicationTaskState::Completed;
                            task.progress = Some(crate::ReplicationProgress {
                                completed: summary.downloaded_tracks
                                    + summary.already_present_tracks
                                    + summary.missing_remote_blobs,
                                total: Some(summary.requested_tracks),
                            });
                            task.message = Some(format!(
                                "Downloaded {} artwork blob(s), {} already present, {} missing on the main node",
                                summary.downloaded_tracks,
                                summary.already_present_tracks,
                                summary.missing_remote_blobs
                            ));
                        }
                    }
                    Err(error) => {
                        eprintln!(
                            "[tape-app] background album artwork download failed for peer {}: {}",
                            peer_id.0, error.message
                        );

                        if let Some(peer) = self
                            .state
                            .replication
                            .peers
                            .iter_mut()
                            .find(|peer| peer.peer_id == peer_id)
                        {
                            peer.status = PeerStatus::Available;
                            peer.last_sync_finished_at_unix_ms = Some(unix_time_ms());
                            peer.last_error = None;
                        }

                        for task in self
                            .state
                            .replication
                            .active_tasks
                            .iter_mut()
                            .filter(|task| {
                                task.id == "download-album-artwork"
                                    && task.peer_id.as_ref() == Some(&peer_id)
                                    && task.state == ReplicationTaskState::Running
                            })
                        {
                            task.state = ReplicationTaskState::Failed;
                            task.message = Some(format!(
                                "Artwork download failed without changing main-node connectivity: {}",
                                error.message
                            ));
                        }
                    }
                }

                let refresh_result = async {
                    self.refresh_album_rows().await?;
                    self.refresh_artist_rows().await
                }
                .await;

                if self.capture_result(refresh_result) {
                    dirty = dirty.with_status();
                }

                dirty
            }
        }
    }

    async fn handle_connection_event(&mut self, event: crate::ConnectionEvent) -> DirtyViews {
        match event {
            crate::ConnectionEvent::PeerStatus(snapshot) => {
                self.apply_connection_snapshot(snapshot);
                DirtyViews::replication().with_status()
            }
            crate::ConnectionEvent::RequestStarted { peer_id, purpose } => {
                if purpose != crate::ConnectionPurpose::Probe {
                    if let Some(peer) = self
                        .state
                        .replication
                        .peers
                        .iter_mut()
                        .find(|peer| peer.peer_id == peer_id)
                    {
                        peer.status = PeerStatus::Syncing;
                        peer.last_error = None;
                    }
                }
                DirtyViews::replication()
            }
            crate::ConnectionEvent::RequestSucceeded { peer_id, .. } => {
                if let Some(peer) = self
                    .state
                    .replication
                    .peers
                    .iter_mut()
                    .find(|peer| peer.peer_id == peer_id)
                {
                    peer.status = PeerStatus::Available;
                    peer.last_error = None;
                    peer.last_sync_finished_at_unix_ms = Some(unix_time_ms());
                }
                DirtyViews::replication().with_status()
            }
            crate::ConnectionEvent::RequestFailed {
                peer_id,
                purpose,
                message,
            } => {
                if let Some(peer) = self
                    .state
                    .replication
                    .peers
                    .iter_mut()
                    .find(|peer| peer.peer_id == peer_id)
                {
                    peer.status = PeerStatus::Offline;
                    peer.last_error = Some(message.clone());
                }
                if purpose != crate::ConnectionPurpose::Probe {
                    self.state.replication.last_error = Some(message);
                }
                DirtyViews::replication().with_status()
            }
        }
    }

    fn apply_connection_snapshot(&mut self, snapshot: PeerConnectionSnapshot) {
        let status = match snapshot.state {
            PeerConnectionState::Unknown | PeerConnectionState::Offline => PeerStatus::Offline,
            PeerConnectionState::Connecting => PeerStatus::Syncing,
            PeerConnectionState::Available => PeerStatus::Available,
            PeerConnectionState::Degraded => PeerStatus::Error,
        };

        match self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|peer| peer.peer_id == snapshot.peer_id)
        {
            Some(peer) => {
                peer.node_id = snapshot.node_id;
                peer.device_name = snapshot.device_name;
                peer.status = status;
                if let Some(last_checked_at_unix_ms) = snapshot.last_checked_at_unix_ms {
                    peer.last_seen_unix_ms = Some(last_checked_at_unix_ms);
                }
                if let Some(last_success_at_unix_ms) = snapshot.last_success_at_unix_ms {
                    peer.last_sync_finished_at_unix_ms = Some(last_success_at_unix_ms);
                }
                if status == PeerStatus::Available || snapshot.last_error.is_some() {
                    peer.last_error = snapshot.last_error;
                }
            }
            None => self.state.replication.peers.push(crate::PeerViewModel {
                peer_id: snapshot.peer_id,
                node_id: snapshot.node_id,
                device_name: snapshot.device_name,
                status,
                last_seen_unix_ms: snapshot.last_checked_at_unix_ms,
                last_sync_started_at_unix_ms: None,
                last_sync_finished_at_unix_ms: snapshot.last_success_at_unix_ms,
                last_error: snapshot.last_error,
            }),
        }
    }

    pub(crate) async fn refresh_discovered_replication_peer(&mut self, peer: DiscoveredPeer) {
        let peer_id = PeerId::from(peer.node_id.0.clone());
        let Some(existing_peer) = self.state.paired_peers.get(&peer_id).cloned() else {
            return;
        };

        let now = unix_time_ms();
        let refreshed_peer = PairedPeer {
            node_id: existing_peer.node_id.clone(),
            device_id: existing_peer.device_id.clone(),
            device_name: peer.device_name.clone(),
            pairing_address: existing_peer.pairing_address,
            replication_address: peer.address,
        };

        self.state
            .paired_peers
            .insert(peer_id.clone(), refreshed_peer.clone());
        let should_track_connection = self
            .catalog
            .library_info()
            .await
            .map(|library_info| {
                !self.state.is_main_node && refreshed_peer.node_id == library_info.main_node_id
            })
            .unwrap_or(false);

        if should_track_connection {
            if let Err(error) = self.connection.register_peer(refreshed_peer.clone()).await {
                self.state.last_error = Some(error.message);
            }
        } else if let Err(error) = self.connection.unregister_peer(peer_id.clone()).await {
            self.state.last_error = Some(error.message);
        }
        self.upsert_peer(
            &refreshed_peer,
            if should_track_connection {
                PeerStatus::Available
            } else {
                PeerStatus::Offline
            },
        );

        if let Some(view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|view| view.peer_id == peer_id)
        {
            view.last_seen_unix_ms = Some(now);
            if should_track_connection {
                view.last_sync_finished_at_unix_ms = Some(now);
                view.last_error = None;
            }
        }

        if let Err(error) = self
            .catalog
            .upsert_known_peer(&KnownPeer {
                node_id: refreshed_peer.node_id,
                device_id: refreshed_peer.device_id,
                last_device_name: refreshed_peer.device_name,
                last_replication_address: Some(refreshed_peer.replication_address.to_string()),
                last_pairing_address: Some(refreshed_peer.pairing_address.to_string()),
                last_seen_at_ms: Some(now),
                last_reachable_at_ms: Some(now),
                last_error: None,
            })
            .await
        {
            self.state.last_error = Some(format!("failed to persist discovered peer: {error}"));
        }

        if let Err(error) = self.start_missing_album_artwork_downloads().await {
            self.state.last_error = Some(error.message);
        }
    }

    pub(crate) async fn submit_pairing_code(&mut self, code: String) -> DirtyViews {
        if !is_pairing_code_valid(&code, self.state.replication.connect.code_len) {
            self.fail_connect_library("The key must contain 6 uppercase alphanumeric characters.");
            self.state.last_error =
                Some("The key must contain 6 uppercase alphanumeric characters.".to_owned());
            return DirtyViews::replication().with_status();
        }

        let Some(peer) = self.state.discovered_pairing_peer.clone() else {
            self.fail_connect_library("No Tape app has been discovered yet.");
            self.state.last_error = Some("No Tape app has been discovered yet.".to_owned());
            return DirtyViews::replication().with_status();
        };

        let address = peer.address;
        self.state.replication.connect.phase = ConnectLibraryPhase::Pairing;
        self.state.replication.connect.message = Some("Sending pairing key...".to_owned());
        eprintln!(
            "[tape-app] submitting pairing code to peer {} at {}",
            peer.node_id.0, address
        );

        let paired_peer = self
            .replication
            .submit_pairing_code(
                DiscoveredPeer {
                    node_id: peer.node_id,
                    device_name: peer.device_name,
                    address,
                    service: DiscoveredPeerService::Pairing,
                },
                PairingCode(code),
            )
            .await;

        if let Err(error) = &paired_peer {
            eprintln!(
                "[tape-app] pairing failed for peer at {}: {}",
                address, error.message
            );
        }

        match paired_peer {
            Ok(peer) => {
                eprintln!(
                    "[tape-app] pairing accepted by peer {} {} pairing={} replication={}",
                    peer.node_id.0,
                    peer.device_name,
                    peer.pairing_address,
                    peer.replication_address
                );
                self.stop_library_discovery_task();
                if let Err(error) = self.connection.register_peer(peer.clone()).await {
                    self.mark_peer_error(&peer, &error.message);
                    self.fail_connect_library(error.message.clone());
                    self.state.last_error = Some(error.message);
                    return DirtyViews::replication().with_status();
                }

                self.state.replication.active_tasks.retain(|task| {
                    task.kind != ReplicationTaskKind::Discover
                        || task.state != ReplicationTaskState::Running
                });
                self.mark_peer_syncing(&peer);
                self.state.replication.connect.phase = ConnectLibraryPhase::Syncing;
                self.state.replication.connect.peer = Some(DiscoveredPeerViewModel {
                    node_id: peer.node_id.clone(),
                    device_name: peer.device_name.clone(),
                    address: peer.replication_address.to_string(),
                });
                self.state.replication.connect.message =
                    Some("Downloading library database...".to_owned());
                self.state.replication.last_error = None;

                // Fetch the peer's database file through app storage staging,
                // then ingest a stable import-ready copy into our empty catalog.
                let temp_path = match self.storage.incoming_database_download_path().await {
                    Ok(path) => path,
                    Err(error) => {
                        eprintln!(
                            "[tape-app] database staging setup failed for peer {}: {}",
                            peer.node_id.0, error.message
                        );
                        self.mark_peer_error(&peer, &error.message);
                        self.fail_connect_library(error.message.clone());
                        self.state.last_error = Some(error.message);
                        return DirtyViews::replication().with_status();
                    }
                };
                match self
                    .connection
                    .fetch_database(
                        peer.clone(),
                        temp_path.clone(),
                        std::sync::Arc::new(|_progress| {}),
                    )
                    .await
                {
                    Ok(size_bytes) => {
                        eprintln!(
                            "[tape-app] database downloaded from peer {} ({} bytes) to {}",
                            peer.node_id.0,
                            size_bytes,
                            temp_path.display()
                        );
                        if let Ok(metadata) = tokio::fs::metadata(&temp_path).await {
                            eprintln!(
                                "[tape-app] downloaded database file metadata len={} readonly={}",
                                metadata.len(),
                                metadata.permissions().readonly()
                            );
                        }
                        self.state.replication.connect.message =
                            Some("Importing library data...".to_owned());

                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

                        let import = match self
                            .storage
                            .promote_incoming_database_for_import(temp_path.clone())
                            .await
                        {
                            Ok(import) => import,
                            Err(error) => {
                                eprintln!(
                                    "[tape-app] database staging promotion failed: {}",
                                    error.message
                                );
                                self.mark_peer_error(&peer, &error.message);
                                self.fail_connect_library(error.message.clone());
                                self.state.last_error = Some(error.message);
                                let _ = self
                                    .storage
                                    .cleanup_temporary_database_artifacts(vec![temp_path])
                                    .await;
                                return DirtyViews::replication().with_status();
                            }
                        };

                        if let Some(metadata) = &import.metadata {
                            eprintln!(
                                "[tape-app] import-ready database metadata len={} readonly={}",
                                metadata.len, metadata.readonly
                            );
                        }

                        if let Err(error) = self.catalog.ingest_database(&import.import_path).await
                        {
                            let message = format!(
                                "failed to ingest database: {error}; {}",
                                import.describe()
                            );
                            eprintln!("[tape-app] {message}");
                            self.mark_peer_error(&peer, &message);
                            self.fail_connect_library(message.clone());
                            self.state.last_error = Some(message);
                            eprintln!(
                                "[tape-app] preserving failed database import artifacts incoming={} import={}",
                                import.incoming_path.display(),
                                import.import_path.display()
                            );
                            return DirtyViews::replication().with_status();
                        }

                        let _ = self
                            .storage
                            .cleanup_temporary_database_artifacts(vec![
                                import.incoming_path,
                                import.import_path,
                            ])
                            .await;

                        let now = unix_time_ms();
                        if let Err(error) = self
                            .catalog
                            .upsert_known_peer(&KnownPeer {
                                node_id: peer.node_id.clone(),
                                device_id: peer.device_id.clone(),
                                last_device_name: peer.device_name.clone(),
                                last_replication_address: Some(
                                    peer.replication_address.to_string(),
                                ),
                                last_pairing_address: Some(peer.pairing_address.to_string()),
                                last_seen_at_ms: Some(now),
                                last_reachable_at_ms: Some(now),
                                last_error: None,
                            })
                            .await
                        {
                            let message = format!("failed to persist main node peer: {error}");
                            eprintln!("[tape-app] {message}");
                            self.mark_peer_error(&peer, &message);
                            self.fail_connect_library(message.clone());
                            self.state.last_error = Some(message);
                            return DirtyViews::replication().with_status();
                        }

                        if let Err(error) = self.refresh_after_metadata_sync().await {
                            eprintln!(
                                "[tape-app] refresh after database ingest failed: {}",
                                error.message
                            );
                            self.mark_peer_error(&peer, &error.message);
                            self.fail_connect_library(error.message.clone());
                            self.state.last_error = Some(error.message);
                            return DirtyViews::replication().with_status();
                        }

                        self.state.replication.active_tasks.retain(|task| {
                            task.kind != ReplicationTaskKind::SyncMetadata
                                || task.state != ReplicationTaskState::Running
                        });
                        self.upsert_peer(&peer, PeerStatus::Available);
                        match self.catalog.library_info().await {
                            Ok(library_info) => {
                                self.state.is_main_node =
                                    library_info.main_node_id == self.catalog.node_id().clone();
                                self.library_name = library_info.library_name;
                            }
                            Err(error) => {
                                let message =
                                    format!("failed to read imported library identity: {error}");
                                eprintln!("[tape-app] {message}");
                                self.mark_peer_error(&peer, &message);
                                self.fail_connect_library(message.clone());
                                self.state.last_error = Some(message);
                                return DirtyViews::replication().with_status();
                            }
                        }
                        self.state.replication.connect.phase = ConnectLibraryPhase::Connected;
                        self.state.replication.connect.message = Some(format!(
                            "Library imported from peer ({} bytes).",
                            size_bytes
                        ));
                        if let Err(error) = self.start_missing_album_artwork_downloads().await {
                            eprintln!(
                                "[tape-app] album artwork download scheduling failed: {}",
                                error.message
                            );
                            self.state.last_error = Some(error.message);
                        } else {
                            self.state.last_error = None;
                        }
                        return DirtyViews::replication()
                            .with_library()
                            .with_library_info()
                            .with_tracklist()
                            .with_status();
                    }
                    Err(error) => {
                        eprintln!(
                            "[tape-app] database fetch failed for peer {} at {}: {}",
                            peer.node_id.0, peer.replication_address, error.message
                        );
                        let _ = self
                            .storage
                            .cleanup_temporary_database_artifacts(vec![temp_path])
                            .await;
                        self.mark_peer_error(&peer, &error.message);
                        self.fail_connect_library(error.message.clone());
                        self.state.last_error = Some(error.message);
                        return DirtyViews::replication().with_status();
                    }
                }
            }
            Err(error) => {
                eprintln!("[tape-app] pairing failed: {}", error.message);
                self.fail_connect_library(error.message.clone());
                self.state.last_error = Some(error.message);
            }
        }

        DirtyViews::replication().with_status()
    }

    pub(crate) async fn cancel_pairing_server(&mut self) {
        self.replication.stop_pairing_server().await;
        self.state.replication.allow_connect = Default::default();
    }

    pub(crate) async fn start_pairing_server(&mut self) -> Result<(), AppError> {
        eprintln!("[tape-app] starting pairing server");
        self.state.replication.allow_connect.phase = AllowConnectPhase::Advertising;
        self.state.replication.allow_connect.message =
            Some("Preparing this library for pairing...".to_owned());

        match self.replication.start_pairing_server().await {
            Ok(session) => {
                eprintln!(
                    "[tape-app] pairing server ready, code={} expires_at={:?}",
                    session.code.0, session.expires_at_unix_ms
                );
                self.state.replication.allow_connect.phase = AllowConnectPhase::AwaitingCode;
                self.state.replication.allow_connect.code = Some(session.code.0);
                self.state.replication.allow_connect.expires_at_unix_ms =
                    Some(session.expires_at_unix_ms);
                self.state.replication.allow_connect.message =
                    Some("Share this code with the new device.".to_owned());
                self.state.replication.last_error = None;
            }
            Err(error) => {
                eprintln!("[tape-app] pairing server failed: {}", error.message);
                self.state.replication.allow_connect.phase = AllowConnectPhase::Failed;
                self.state.replication.allow_connect.message = Some(error.message.clone());
                self.state.replication.last_error = Some(error.message);
            }
        }

        Ok(())
    }

    pub(crate) fn fail_replication_for_peer(
        &mut self,
        peer_id: Option<PeerId>,
        message: impl Into<String>,
    ) {
        let message = message.into();
        if let Some(peer_id) = peer_id.as_ref() {
            if let Some(peer) = self
                .state
                .replication
                .peers
                .iter_mut()
                .find(|peer| &peer.peer_id == peer_id)
            {
                peer.status = PeerStatus::Error;
                peer.last_error = Some(message.clone());
            }
        }
        self.state.replication.last_error = Some(message);
    }

    fn fail_connect_library(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.state.replication.connect.phase = ConnectLibraryPhase::Failed;
        self.state.replication.connect.message = Some(message.clone());
        self.state.replication.last_error = Some(message);
    }

    async fn refresh_after_metadata_sync(&mut self) -> Result<(), AppError> {
        self.state.library_track_buffer.clear();
        self.refresh_library_rows().await?;
        self.refresh_album_rows().await?;
        self.refresh_artist_rows().await?;
        self.refresh_tracklist_preview().await
    }

    fn mark_peer_syncing(&mut self, peer: &PairedPeer) {
        let now = unix_time_ms();
        let peer_id = peer_id_for(peer);
        self.state
            .paired_peers
            .insert(peer_id.clone(), peer.clone());
        self.upsert_peer(peer, PeerStatus::Syncing);
        if let Some(view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|view| view.peer_id == peer_id)
        {
            view.last_sync_started_at_unix_ms = Some(now);
            view.last_error = None;
        }

        self.upsert_task(
            "sync-metadata",
            ReplicationTaskKind::SyncMetadata,
            ReplicationTaskState::Running,
            Some(peer_id),
            Some("Synchronizing metadata".to_owned()),
        );
    }

    fn mark_peer_error(&mut self, peer: &PairedPeer, message: &str) {
        let now = unix_time_ms();
        let peer_id = peer_id_for(peer);
        self.upsert_peer(peer, PeerStatus::Error);
        if let Some(view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|view| view.peer_id == peer_id)
        {
            if view.last_sync_started_at_unix_ms.is_none() {
                view.last_sync_started_at_unix_ms = Some(now);
            }
            view.last_sync_finished_at_unix_ms = Some(now);
            view.last_error = Some(message.to_owned());
        }

        self.upsert_task(
            "sync-metadata",
            ReplicationTaskKind::SyncMetadata,
            ReplicationTaskState::Failed,
            Some(peer_id),
            Some(message.to_owned()),
        );
        self.state.replication.last_error = Some(message.to_owned());
    }

    fn upsert_peer(&mut self, peer: &PairedPeer, status: PeerStatus) {
        let peer_id = peer_id_for(peer);
        match self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|view| view.peer_id == peer_id)
        {
            Some(view) => {
                view.node_id = peer.node_id.clone();
                view.device_name = peer.device_name.clone();
                view.status = status;
            }
            None => self.state.replication.peers.push(crate::PeerViewModel {
                peer_id,
                node_id: peer.node_id.clone(),
                device_name: peer.device_name.clone(),
                status,
                last_seen_unix_ms: Some(unix_time_ms()),
                last_sync_started_at_unix_ms: None,
                last_sync_finished_at_unix_ms: None,
                last_error: None,
            }),
        }
    }

    fn upsert_task(
        &mut self,
        id: &str,
        kind: ReplicationTaskKind,
        state: ReplicationTaskState,
        peer_id: Option<PeerId>,
        message: Option<String>,
    ) {
        match self
            .state
            .replication
            .active_tasks
            .iter_mut()
            .find(|task| task.id == id)
        {
            Some(task) => {
                task.kind = kind;
                task.state = state;
                task.peer_id = peer_id;
                task.message = message;
                task.progress = None;
            }
            None => self
                .state
                .replication
                .active_tasks
                .push(ReplicationTaskViewModel {
                    id: id.to_owned(),
                    kind,
                    state,
                    peer_id,
                    progress: None,
                    message,
                }),
        }
    }

    fn stop_library_discovery_task(&mut self) {
        if let Some(task) = self.library_discovery_task.take() {
            task.abort();
        }
    }
}

fn is_pairing_code_valid(code: &str, expected_len: usize) -> bool {
    code.len() == expected_len
        && code
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
}

fn peer_id_for(peer: &PairedPeer) -> PeerId {
    PeerId::from(peer.node_id.0.clone())
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}
