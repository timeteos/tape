use tape_catalog::{AddTag, BlobCacheEntry, BlobCacheStatus, KnownPeer};
use tape_core::tracklist::{TrackList, TrackListPosition};
use tape_core::{TagId, TrackId};
use tape_playback::{PlaybackEvent, PlaybackSnapshot, PlaybackStatus};

use crate::app_shell::AppCommand;
use crate::{
    AppError, PeerId, PeerStatus, ReplicationProgress, ReplicationTaskKind, ReplicationTaskState,
    ReplicationTaskViewModel, SyncReason,
};

use super::state::PREVIOUS_TRACK_THRESHOLD_MS;
use super::{AppController, DirtyViews, ReplicationControllerEvent, build_tracklist_from_view};

impl AppController {
    pub(crate) async fn handle_command(&mut self, command: AppCommand) -> DirtyViews {
        let (result, mut dirty) = match command {
            AppCommand::SetSearchQuery(query) => {
                self.state.library_query.search_query = query;
                self.state.requested_track_range = 0..0;
                self.state.library_track_buffer.clear();
                self.state.selected_album_id = None;
                self.state.selected_artist_id = None;
                let r = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                (r.and(r2).and(r3), DirtyViews::library().with_search())
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.library_query.group_by = group_by;
                self.state.selected_album_id = None;
                self.state.selected_artist_id = None;
                let r = self.refresh_album_rows().await;
                let r2 = self.refresh_artist_rows().await;
                (r.and(r2), DirtyViews::library())
            }
            AppCommand::SetLibraryTrackVisibleRange { start, end } => (
                self.set_library_track_visible_range(start..end).await,
                DirtyViews::library(),
            ),
            AppCommand::ToggleAlbumSort(attribute) => {
                if self.state.album_sort_attribute == attribute {
                    self.state.album_sort_ascending = !self.state.album_sort_ascending;
                } else {
                    self.state.album_sort_attribute = attribute;
                    self.state.album_sort_ascending = true;
                }
                (self.refresh_album_rows().await, DirtyViews::library())
            }
            AppCommand::ViewAlbum(album_id) => {
                self.state.selected_album_id = Some(album_id);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::BackFromAlbum => {
                self.state.selected_album_id = None;
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ViewArtist(artist_id) => {
                self.state.selected_artist_id = Some(artist_id);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::BackFromArtist => {
                self.state.selected_artist_id = None;
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ToggleSort(attribute) => {
                if self.state.library_query.sort_attribute == attribute {
                    self.state.library_query.sort_ascending =
                        !self.state.library_query.sort_ascending;
                } else {
                    self.state.library_query.sort_attribute = attribute;
                    self.state.library_query.sort_ascending = true;
                }
                self.state.requested_track_range = 0..0;
                self.state.library_track_buffer.clear();
                (self.refresh_library_rows().await, DirtyViews::library())
            }
            AppCommand::SelectTrack(track_id) => {
                self.state.selected_track_id = Some(track_id);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ActivateTrackFromView {
                track_id,
                shuffling,
            } => (
                self.activate_track_from_view(track_id, shuffling).await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::ActivateTracklistEntry(position) => (
                self.activate_tracklist_entry(position).await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::PlayTrack(track_id) => {
                self.state.selected_track_id = Some(track_id.clone());
                let result = match self.playback.play_track(track_id).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        match self.refresh_artwork_path().await {
                            Ok(()) => self.refresh_tracklist_preview().await,
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player().with_library().with_tracklist())
            }
            AppCommand::TogglePlayback => {
                let result = match self.toggle_playback().await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(error),
                };
                (result, DirtyViews::player())
            }
            AppCommand::SnapTracklistToCurrent => (
                self.snap_tracklist_to_current().await,
                DirtyViews::tracklist(),
            ),
            AppCommand::ClearTracklist => {
                self.state.tracklist = None;
                self.state.tracklist_preview_start = 0;
                self.state.tracklist_preview.clear();
                (Ok(()), DirtyViews::tracklist())
            }
            AppCommand::Previous => (
                self.previous_track().await,
                DirtyViews::player().with_library().with_tracklist(),
            ),
            AppCommand::Seek(position_ms) => {
                let result = match self.playback.seek(position_ms).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player())
            }
            AppCommand::Skip => {
                let result = match self.advance_tracklist_cursor().await {
                    Ok(Some(next_track_id)) => {
                        match self.playback.play_track(next_track_id).await {
                            Ok(snapshot) => {
                                self.state.playback_snapshot = snapshot;
                                self.sync_selection_to_playback();
                                match self.refresh_artwork_path().await {
                                    Ok(()) => self.refresh_tracklist_preview().await,
                                    Err(error) => Err(error),
                                }
                            }
                            Err(error) => Err(AppError::from(error)),
                        }
                    }
                    Ok(None) => match self.playback.skip().await {
                        Ok(snapshot) => {
                            self.state.playback_snapshot = snapshot;
                            self.sync_selection_to_playback();
                            self.refresh_artwork_path().await
                        }
                        Err(error) => Err(AppError::from(error)),
                    },
                    Err(error) => Err(error),
                };
                (result, DirtyViews::player().with_library().with_tracklist())
            }
            AppCommand::RestartCurrentTrack => {
                let result = match self.playback.seek(0).await {
                    Ok(snapshot) => {
                        self.state.playback_snapshot = snapshot;
                        self.refresh_artwork_path().await
                    }
                    Err(error) => Err(AppError::from(error)),
                };
                (result, DirtyViews::player())
            }
            AppCommand::ImportPath(path) => {
                let result = tape_import::import_path(&self.catalog, &path).await;
                match result {
                    Ok(_summary) => {
                        self.state.library_track_buffer.clear();
                        let r1 = self.refresh_library_rows().await;
                        let r2 = self.refresh_album_rows().await;
                        let r3 = self.refresh_artist_rows().await;
                        let r4 = self.start_missing_album_artwork_downloads().await;
                        let r5 = self.refresh_tags().await;
                        (
                            r1.and(r2).and(r3).and(r4).and(r5),
                            DirtyViews::library().with_status().with_tags(),
                        )
                    }
                    Err(error) => (Err(AppError::new(error.to_string())), DirtyViews::status()),
                }
            }
            AppCommand::RefreshLibrary => {
                self.state.library_track_buffer.clear();
                let r1 = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                let r4 = self.refresh_tracklist_preview().await;
                let r5 = self.start_missing_album_artwork_downloads().await;
                let r6 = self.refresh_tags().await;
                (
                    r1.and(r2).and(r3).and(r4).and(r5).and(r6),
                    DirtyViews::library().with_tracklist().with_tags(),
                )
            }
            AppCommand::StartLibraryDiscovery => (
                self.start_library_discovery().await,
                DirtyViews::replication(),
            ),
            AppCommand::StopLibraryDiscovery => {
                self.stop_library_discovery();
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::SubmitPairingCode(code) => return self.submit_pairing_code(code).await,
            AppCommand::StartPairingServer => {
                (self.start_pairing_server().await, DirtyViews::replication())
            }
            AppCommand::CancelPairingServer => {
                self.cancel_pairing_server().await;
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::SyncLibrary(peer_id) => {
                let result = self
                    .request_sync_for_peer(peer_id, SyncReason::Manual)
                    .await;
                (result, DirtyViews::replication())
            }
            AppCommand::SyncAllLibraries => {
                let result = self
                    .sync_engine
                    .request_sync_all_available(SyncReason::Manual)
                    .await;
                (result, DirtyViews::replication())
            }
            AppCommand::DownloadTrackFromMainNode { track_id } => {
                let result = self.start_download_from_main_node(vec![track_id]).await;
                let refresh = self.refresh_active_library_projection().await;
                (
                    result.and(refresh),
                    DirtyViews {
                        library: true,
                        tracklist: true,
                        status: true,
                        replication: true,
                        library_info: true,
                        ..DirtyViews::default()
                    },
                )
            }
            AppCommand::DownloadTracksFromMainNode { track_ids } => {
                let result = self.start_download_from_main_node(track_ids).await;
                let refresh = self.refresh_active_library_projection().await;
                (
                    result.and(refresh),
                    DirtyViews {
                        library: true,
                        tracklist: true,
                        status: true,
                        replication: true,
                        library_info: true,
                        ..DirtyViews::default()
                    },
                )
            }
            AppCommand::DownloadTrack { track_id, peer_id } => {
                self.fail_replication_for_peer(
                    Some(peer_id),
                    format!("Track download for {} is not implemented yet.", track_id.0),
                );
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::DownloadTracks { track_ids, peer_id } => {
                self.fail_replication_for_peer(
                    Some(peer_id),
                    format!(
                        "Track download for {} tracks is not implemented yet.",
                        track_ids.len()
                    ),
                );
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::DownloadTracksWithTag { tag_id, peer_id } => {
                self.fail_replication_for_peer(
                    Some(peer_id),
                    format!(
                        "Track download for tag {} is not implemented yet.",
                        tag_id.0
                    ),
                );
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::ToggleTrackTag { track_id, tag_id } => {
                let result = self.toggle_track_tag(track_id, tag_id).await;
                self.state.library_track_buffer.clear();
                let refresh = self.refresh_active_library_projection().await;
                let tags = self.refresh_tags().await;
                (
                    result.and(refresh).and(tags),
                    DirtyViews::library().with_tags(),
                )
            }
            AppCommand::CreateTag { name, track_id } => {
                let result = self.create_tag(name, track_id).await;
                self.state.library_track_buffer.clear();
                let refresh = self.refresh_active_library_projection().await;
                let tags = self.refresh_tags().await;
                (
                    result.and(refresh).and(tags),
                    DirtyViews::library().with_tags(),
                )
            }
            AppCommand::SetSelectedTags(tags) => {
                self.state.library_query.selected_tags = tags;
                self.state.requested_track_range = 0..0;
                self.state.library_track_buffer.clear();
                self.state.selected_album_id = None;
                self.state.selected_artist_id = None;
                let r = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                let r4 = self.refresh_tags().await;
                (r.and(r2).and(r3).and(r4), DirtyViews::library().with_tags())
            }
            AppCommand::RefreshPeerStatus(peer_id) => (
                self.refresh_peer_status(peer_id).await,
                DirtyViews::replication()
                    .with_library()
                    .with_tracklist()
                    .with_library_info()
                    .with_status(),
            ),
            AppCommand::RefreshAllPeerStatuses => (
                self.refresh_all_peer_statuses().await,
                DirtyViews::replication()
                    .with_library()
                    .with_tracklist()
                    .with_library_info()
                    .with_status(),
            ),
        };

        if self.capture_result(result) {
            dirty = dirty.with_status();
        }

        dirty
    }

    async fn toggle_track_tag(&mut self, track_id: TrackId, tag_id: TagId) -> Result<(), AppError> {
        let Some(track) = self.catalog.track(&track_id).await? else {
            return Err(AppError::new(format!(
                "Track {} was not found.",
                track_id.0
            )));
        };

        if track.tags.iter().any(|id| *id == tag_id) {
            self.catalog.remove_tag_from_track(track_id, tag_id).await?;
        } else {
            self.catalog.add_tag_to_track(track_id, tag_id).await?;
        }
        Ok(())
    }

    async fn create_tag(
        &mut self,
        name: String,
        track_id: Option<TrackId>,
    ) -> Result<(), AppError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::new("Tag name cannot be empty."));
        }

        let tag_id = self.unused_tag_id(name).await?;
        self.catalog
            .add_tag(AddTag {
                tag_id: tag_id.clone(),
                name: name.to_owned(),
            })
            .await?;

        if let Some(track_id) = track_id {
            self.catalog.add_tag_to_track(track_id, tag_id).await?;
        }

        Ok(())
    }

    async fn unused_tag_id(&self, name: &str) -> Result<TagId, AppError> {
        let slug = tag_slug(name);
        for _ in 0..16 {
            let tag_id = TagId::from(format!("tag-{slug}-{:016x}", rand::random::<u64>()));
            if self.catalog.tag(&tag_id).await?.is_none() {
                return Ok(tag_id);
            }
        }

        Err(AppError::new("Could not allocate a unique tag id."))
    }

    async fn start_download_from_main_node(
        &mut self,
        track_ids: Vec<TrackId>,
    ) -> Result<(), AppError> {
        if track_ids.is_empty() {
            return Ok(());
        }

        if self.state.is_main_node {
            return Err(AppError::new(
                "This device is the main node; tracks are expected to already be local here.",
            ));
        }

        let library_info = self.catalog.library_info().await?;
        let main_node_id = library_info.main_node_id;
        let peer_id = PeerId::from(main_node_id.0.clone());
        let Some(peer) = self.state.paired_peers.get(&peer_id).cloned() else {
            return Err(AppError::new(
                "No main node is paired yet. Connect this library to a main node first.",
            ));
        };

        let snapshot = self.connection.probe(peer.clone()).await?;
        if !matches!(snapshot.state, crate::PeerConnectionState::Available) {
            self.catalog.reset_downloading_blobs_to_missing().await?;
            self.refresh_active_library_projection().await?;
            self.refresh_tracklist_preview().await?;

            if let Some(peer_view) = self
                .state
                .replication
                .peers
                .iter_mut()
                .find(|peer_view| peer_view.peer_id == peer_id)
            {
                peer_view.status = PeerStatus::Offline;
                peer_view.last_error = Some("Main node is unavailable for download.".to_owned());
            }

            return Err(AppError::new("Main node is unavailable for download."));
        }

        self.mark_tracks_as_downloading(&track_ids).await?;

        if let Some(peer_view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|peer_view| peer_view.peer_id == peer_id)
        {
            peer_view.status = PeerStatus::Syncing;
            peer_view.last_error = None;
        }

        let task_id = format!("download-tracks-{}", peer_id.0);
        self.state
            .replication
            .active_tasks
            .retain(|task| task.id != task_id);
        self.state
            .replication
            .active_tasks
            .push(ReplicationTaskViewModel {
                id: task_id,
                kind: ReplicationTaskKind::DownloadTracks,
                state: ReplicationTaskState::Running,
                peer_id: Some(peer_id.clone()),
                progress: Some(ReplicationProgress {
                    completed: 0,
                    total: Some(track_ids.len()),
                }),
                message: Some(format!("Downloading {} track(s)", track_ids.len())),
            });

        let blob_transfer = self.blob_transfer.clone();
        let events = self.replication_events_tx.clone();
        let event_peer_id = peer_id;
        let event_track_ids = track_ids.clone();
        tokio::spawn(async move {
            let result = blob_transfer
                .request_download(crate::BlobDownloadRequest {
                    peer: peer.clone(),
                    track_ids,
                })
                .await;

            match &result {
                Ok(summary) => {
                    eprintln!(
                        "[tape-app] track download completed from peer {} downloaded={} already_present={} missing={}",
                        peer.node_id.0,
                        summary.downloaded_tracks,
                        summary.already_present_tracks,
                        summary.missing_remote_blobs
                    );
                }
                Err(error) => {
                    eprintln!(
                        "[tape-app] track download failed from peer {}: {}",
                        peer.node_id.0, error.message
                    );
                }
            }

            let _ = events.send(ReplicationControllerEvent::DownloadTracksFinished {
                peer_id: event_peer_id,
                track_ids: event_track_ids,
                result: result.map_err(|error| tape_replication::ReplicationError {
                    message: error.message,
                }),
            });
        });

        Ok(())
    }

    async fn request_sync_for_peer(
        &mut self,
        peer_id: PeerId,
        reason: SyncReason,
    ) -> Result<(), AppError> {
        self.restore_known_peers_from_catalog().await?;
        let Some(peer) = self.state.paired_peers.get(&peer_id).cloned() else {
            return Err(AppError::new(
                "No persisted replication address is available for this peer.",
            ));
        };
        self.sync_engine.request_sync(peer, reason).await
    }

    async fn mark_tracks_as_downloading(&self, track_ids: &[TrackId]) -> Result<(), AppError> {
        for track_id in track_ids {
            let Some(track) = self.catalog.track(track_id).await? else {
                continue;
            };

            if self
                .catalog
                .blob_entry(&track.blob_id)
                .await?
                .is_some_and(|entry| {
                    entry.status == BlobCacheStatus::Present
                        && entry.local_path.is_some_and(|path| path.exists())
                })
            {
                continue;
            }

            self.catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: track.blob_id,
                    status: BlobCacheStatus::Downloading,
                    local_path: None,
                    size_bytes: None,
                })
                .await?;
        }

        Ok(())
    }

    pub(crate) async fn refresh_all_peer_statuses(&mut self) -> Result<(), AppError> {
        self.restore_known_peers_from_catalog().await?;

        if self.state.is_main_node {
            return Ok(());
        }

        let library_info = self.catalog.library_info().await?;
        let peer_id = PeerId::from(library_info.main_node_id.0);

        if self.state.paired_peers.contains_key(&peer_id) {
            self.refresh_peer_status(peer_id).await?;
        }

        Ok(())
    }

    async fn refresh_peer_status(&mut self, peer_id: PeerId) -> Result<(), AppError> {
        self.restore_known_peers_from_catalog().await?;
        let library_info = self.catalog.library_info().await?;
        if self.state.is_main_node || peer_id.0 != library_info.main_node_id.0.as_str() {
            return Ok(());
        }

        let Some(peer) = self.state.paired_peers.get(&peer_id).cloned() else {
            if let Some(peer_view) = self
                .state
                .replication
                .peers
                .iter_mut()
                .find(|peer| peer.peer_id == peer_id)
            {
                peer_view.status = PeerStatus::Offline;
                peer_view.last_error =
                    Some("No persisted replication address is available for this peer.".to_owned());
            }

            return Err(AppError::new(
                "No persisted replication address is available for this peer.",
            ));
        };

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or_default();

        let snapshot = self.connection.probe(peer.clone()).await?;
        let is_available = matches!(snapshot.state, crate::PeerConnectionState::Available);

        if !is_available {
            let mut rediscovered_peer = None;
            let mut discovery = self.replication.discover_peers().await?;
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);

            while tokio::time::Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, discovery.next_event()).await {
                    Ok(Some(tape_replication::DiscoveryEvent::PeerFound(discovered)))
                        if discovered.node_id == peer.node_id
                            && discovered.service
                                == tape_replication::DiscoveredPeerService::Replication =>
                    {
                        rediscovered_peer = Some(discovered);
                        break;
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }

            if let Some(discovered_peer) = rediscovered_peer {
                self.refresh_discovered_replication_peer(discovered_peer)
                    .await;
                return Ok(());
            }

            self.catalog.reset_downloading_blobs_to_missing().await?;
            self.refresh_active_library_projection().await?;
            self.refresh_tracklist_preview().await?;
        }

        if let Some(peer_view) = self
            .state
            .replication
            .peers
            .iter_mut()
            .find(|peer_view| peer_view.peer_id == peer_id)
        {
            peer_view.status = if is_available {
                PeerStatus::Available
            } else {
                PeerStatus::Offline
            };
            peer_view.last_seen_unix_ms = Some(now);
            peer_view.last_sync_finished_at_unix_ms = if is_available {
                Some(now)
            } else {
                peer_view.last_sync_finished_at_unix_ms
            };
            peer_view.last_error = if is_available {
                None
            } else {
                Some("Peer is offline.".to_owned())
            };
        }

        let existing = self.catalog.known_peer(&peer.node_id).await?;
        self.catalog
            .upsert_known_peer(&KnownPeer {
                node_id: peer.node_id,
                device_id: peer.device_id,
                last_device_name: peer.device_name,
                last_replication_address: Some(peer.replication_address.to_string()),
                last_pairing_address: Some(peer.pairing_address.to_string()),
                last_seen_at_ms: Some(now),
                last_reachable_at_ms: if is_available {
                    Some(now)
                } else {
                    existing
                        .as_ref()
                        .and_then(|known_peer| known_peer.last_reachable_at_ms)
                },
                last_error: if is_available {
                    None
                } else {
                    Some("Peer is offline.".to_owned())
                },
            })
            .await?;

        Ok(())
    }

    pub(crate) async fn handle_playback_event(&mut self, event: PlaybackEvent) -> DirtyViews {
        let before = self.library_selection_signature();
        let (result, mut dirty) = match event {
            PlaybackEvent::Finished { .. } => match self.advance_tracklist_cursor().await {
                Ok(Some(next_track_id)) => {
                    let result = async {
                        let snapshot = self.playback.play_track(next_track_id).await?;
                        self.state.playback_snapshot = snapshot;
                        self.sync_selection_to_playback();
                        self.refresh_artwork_path().await?;
                        self.refresh_tracklist_preview().await
                    }
                    .await;
                    (result, DirtyViews::player().with_library().with_tracklist())
                }
                Ok(None) => (self.refresh_playback_state().await, DirtyViews::player()),
                Err(error) => (Err(error), DirtyViews::player().with_tracklist()),
            },
            PlaybackEvent::Started { .. }
            | PlaybackEvent::Resumed { .. }
            | PlaybackEvent::Paused { .. }
            | PlaybackEvent::Seeked { .. }
            | PlaybackEvent::Skipped { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::QueueReplaced { .. }
            | PlaybackEvent::MetricsRecorded { .. } => {
                (self.refresh_playback_state().await, DirtyViews::player())
            }
            PlaybackEvent::Error { message, .. } => {
                self.state.last_error = Some(message);
                (Ok(()), DirtyViews::status())
            }
        };

        if self.library_selection_signature() != before {
            dirty = dirty.with_library();
        }
        if self.capture_result(result) {
            dirty = dirty.with_status();
        }
        dirty
    }

    async fn previous_track(&mut self) -> Result<(), AppError> {
        let snapshot = self.playback.snapshot().await?;
        self.state.playback_snapshot = snapshot.clone();

        let should_rewind_tracklist = snapshot.position_ms <= PREVIOUS_TRACK_THRESHOLD_MS;
        if should_rewind_tracklist {
            if let Some(previous_track_id) = self.rewind_tracklist_cursor().await? {
                self.state.playback_snapshot = self.playback.play_track(previous_track_id).await?;
                self.sync_selection_to_playback();
                self.refresh_artwork_path().await?;
                return self.refresh_tracklist_preview().await;
            }
        }

        self.state.playback_snapshot = self.playback.seek(0).await?;
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn snap_tracklist_to_current(&mut self) -> Result<(), AppError> {
        if self.state.tracklist.is_none() {
            return Ok(());
        }

        self.state.tracklist_preview_start = self
            .state
            .tracklist
            .as_ref()
            .and_then(TrackList::current_flat_index)
            .unwrap_or_default();
        self.refresh_tracklist_preview().await
    }

    async fn toggle_playback(&self) -> Result<PlaybackSnapshot, AppError> {
        let snapshot = self.playback.snapshot().await?;

        match snapshot.status {
            PlaybackStatus::Playing => self.playback.pause().await.map_err(AppError::from),
            PlaybackStatus::Paused => self.playback.play().await.map_err(AppError::from),
            PlaybackStatus::Stopped => {
                let track_id = self
                    .state
                    .selected_track_id
                    .clone()
                    .or(snapshot.selected_track_id)
                    .ok_or_else(|| {
                        AppError::new("cannot start playback without a selected track")
                    })?;

                self.playback
                    .play_track(track_id)
                    .await
                    .map_err(AppError::from)
            }
        }
    }

    async fn activate_track_from_view(
        &mut self,
        track_id: TrackId,
        shuffling: bool,
    ) -> Result<(), AppError> {
        let snapshot = self.playback.snapshot().await?;
        self.state.playback_snapshot = snapshot.clone();
        self.state.selected_track_id = Some(track_id.clone());

        match self.state.tracklist.as_mut() {
            None => {
                self.state.tracklist =
                    Some(self.build_tracklist_from_view(&track_id, shuffling).await?);
                self.state.tracklist_preview_start = self
                    .state
                    .tracklist
                    .as_ref()
                    .and_then(TrackList::current_flat_index)
                    .unwrap_or_default();
            }
            Some(tracklist) => {
                let track_key = self
                    .state
                    .track_keys_by_id
                    .get(&track_id)
                    .copied()
                    .ok_or_else(|| AppError::new(format!("unknown track {}", track_id.0)))?;

                if tracklist.current() != Some(track_key) {
                    tracklist.play_now(track_key);
                }
            }
        }

        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn activate_tracklist_entry(
        &mut self,
        position: TrackListPosition,
    ) -> Result<(), AppError> {
        let Some(tracklist) = self.state.tracklist.as_mut() else {
            return Ok(());
        };
        let Some(track_key) = tracklist.click(position.index, position.at) else {
            return Ok(());
        };
        let track_id = self.track_id_for_key(track_key)?;

        self.state.selected_track_id = Some(track_id.clone());
        self.state.playback_snapshot = self.playback.play_track(track_id).await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await?;
        self.refresh_tracklist_preview().await
    }

    async fn build_tracklist_from_view(
        &mut self,
        track_id: &TrackId,
        shuffling: bool,
    ) -> Result<super::AppTrackList, AppError> {
        let filter = if self.state.library_query.search_query.trim().is_empty() {
            tape_core::TrackFilter::All
        } else {
            tape_core::TrackFilter::text(&self.state.library_query.search_query)
        };
        let tracks = self
            .catalog
            .tracks(
                tape_core::TrackQuery::new()
                    .filter(filter)
                    .sort(self.library_track_sort())
                    .sort_ascending(self.state.library_query.sort_ascending),
            )
            .await?;
        let (track_catalog, track_keys_by_id) = super::build_track_lookup(&tracks);
        self.state.track_catalog = track_catalog;
        self.state.track_keys_by_id = track_keys_by_id;

        build_tracklist_from_view(
            &tracks,
            &self.state.track_keys_by_id,
            track_id,
            &self.state.library_query,
            shuffling,
        )
        .ok_or_else(|| {
            AppError::new(format!(
                "track {} is not visible in the current view",
                track_id.0
            ))
        })
    }

    async fn advance_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        self.state
            .tracklist
            .as_mut()
            .and_then(TrackList::next)
            .map(|track_key| self.track_id_for_key(track_key))
            .transpose()
    }

    async fn rewind_tracklist_cursor(&mut self) -> Result<Option<TrackId>, AppError> {
        self.state
            .tracklist
            .as_mut()
            .and_then(TrackList::previous)
            .map(|track_key| self.track_id_for_key(track_key))
            .transpose()
    }
}

fn tag_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for ch in name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_was_dash = false;
        } else if !last_was_dash && !slug.is_empty() {
            slug.push('-');
            last_was_dash = true;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }

    if slug.is_empty() {
        "tag".to_owned()
    } else {
        slug
    }
}
