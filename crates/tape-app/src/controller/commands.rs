use tape_core::TrackId;
use tape_core::tracklist::{TrackList, TrackListPosition};
use tape_playback::{PlaybackEvent, PlaybackSnapshot, PlaybackStatus};

use crate::AppError;
use crate::app_shell::AppCommand;

use super::state::PREVIOUS_TRACK_THRESHOLD_MS;
use super::{AppController, DirtyViews, build_tracklist_from_view};

impl AppController {
    pub(crate) async fn handle_command(&mut self, command: AppCommand) -> DirtyViews {
        let (result, mut dirty) = match command {
            AppCommand::SetSearchQuery(query) => {
                self.state.library_query.search_query = query;
                self.state.selected_album_index = None;
                self.state.selected_artist_index = None;
                let r = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                (r.and(r2).and(r3), DirtyViews::library().with_search())
            }
            AppCommand::SetGroupBy(group_by) => {
                self.state.library_query.group_by = group_by;
                self.state.selected_album_index = None;
                self.state.selected_artist_index = None;
                let r = self.refresh_album_rows().await;
                let r2 = self.refresh_artist_rows().await;
                (r.and(r2), DirtyViews::library())
            }
            AppCommand::ToggleAlbumSort(attribute) => {
                if self.state.album_sort_attribute == attribute {
                    self.state.album_sort_ascending = !self.state.album_sort_ascending;
                } else {
                    self.state.album_sort_attribute = attribute;
                    self.state.album_sort_ascending = true;
                }
                (self.refresh_album_rows().await, DirtyViews::library())
            }
            AppCommand::ViewAlbum(index) => {
                self.state.selected_album_index = Some(index);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::BackFromAlbum => {
                self.state.selected_album_index = None;
                (Ok(()), DirtyViews::library())
            }
            AppCommand::ViewArtist(index) => {
                self.state.selected_artist_index = Some(index);
                (Ok(()), DirtyViews::library())
            }
            AppCommand::BackFromArtist => {
                self.state.selected_artist_index = None;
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
                        let r1 = self.refresh_library_rows().await;
                        let r2 = self.refresh_album_rows().await;
                        let r3 = self.refresh_artist_rows().await;
                        (r1.and(r2).and(r3), DirtyViews::library().with_status())
                    }
                    Err(error) => (Err(AppError::new(error.to_string())), DirtyViews::status()),
                }
            }
            AppCommand::RefreshLibrary => {
                let r1 = self.refresh_library_rows().await;
                let r2 = self.refresh_album_rows().await;
                let r3 = self.refresh_artist_rows().await;
                let r4 = self.refresh_tracklist_preview().await;
                (
                    r1.and(r2).and(r3).and(r4),
                    DirtyViews::library().with_tracklist(),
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
                self.cancel_pairing_server();
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::SyncLibrary(peer_id) => {
                self.fail_replication_for_peer(
                    Some(peer_id),
                    "Metadata sync is not available until peers are persisted.",
                );
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::SyncAllLibraries => {
                if self.state.replication.peers.is_empty() {
                    self.fail_replication("No paired library peers are configured yet.");
                } else {
                    self.fail_replication("Metadata sync is not implemented yet.");
                }
                (Ok(()), DirtyViews::replication())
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
            AppCommand::RefreshPeerStatus(peer_id) => {
                self.fail_replication_for_peer(
                    Some(peer_id),
                    "Peer status checks are not available until peers are persisted.",
                );
                (Ok(()), DirtyViews::replication())
            }
            AppCommand::RefreshAllPeerStatuses => {
                if self.state.replication.peers.is_empty() {
                    self.fail_replication("No paired library peers are configured yet.");
                } else {
                    self.fail_replication("Peer status checks are not implemented yet.");
                }
                (Ok(()), DirtyViews::replication())
            }
        };

        if self.capture_result(result) {
            dirty = dirty.with_status();
        }

        dirty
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
        let mut tracks = self
            .catalog
            .search_tracks(&self.state.library_query.search_query)
            .await?;
        super::util::sort_tracks(
            &mut tracks,
            self.state.library_query.sort_attribute,
            self.state.library_query.sort_ascending,
        );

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
