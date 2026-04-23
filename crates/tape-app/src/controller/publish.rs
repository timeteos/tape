use tape_core::TrackId;
use tape_core::tracklist::TrackList;

use crate::{
    AlbumData, AlbumDetailViewModel, ArtistData, LibraryData, LibraryGroupBy, LibraryViewModel,
    PlayerViewModel, SearchBarViewModel, StatusViewModel, TagsViewModel, TrackData,
    TrackRowViewModel, TracklistViewModel,
};

use super::{AppController, DirtyViews, build_library_header};

impl AppController {
    pub(crate) fn publish_if_changed(&mut self, dirty: DirtyViews) {
        if dirty.player {
            let player_view = self.build_player_view_model();
            if player_view != self.last_player_view {
                self.last_player_view = player_view.clone();
                let _ = self.player_view.send(player_view);
            }
        }

        if dirty.library {
            let library_view = self.build_library_view_model();
            if library_view != self.last_library_view {
                self.last_library_view = library_view.clone();
                let _ = self.library_view.send(library_view);
            }
        }

        if dirty.tracklist {
            let tracklist_view = self.build_tracklist_view_model();
            if tracklist_view != self.last_tracklist_view {
                self.last_tracklist_view = tracklist_view.clone();
                let _ = self.tracklist_view.send(tracklist_view);
            }
        }

        if dirty.search {
            let search_view = self.build_search_view_model();
            if search_view != self.last_search_view {
                self.last_search_view = search_view.clone();
                let _ = self.search_view.send(search_view);
            }
        }

        if dirty.tags {
            let tags_view = self.build_tags_view_model();
            if tags_view != self.last_tags_view {
                self.last_tags_view = tags_view.clone();
                let _ = self.tags_view.send(tags_view);
            }
        }

        if dirty.status {
            let status_view = self.build_status_view_model();
            if status_view != self.last_status_view {
                self.last_status_view = status_view.clone();
                let _ = self.status_view.send(status_view);
            }
        }
    }

    pub(crate) fn build_player_view_model(&self) -> Option<PlayerViewModel> {
        let current_track = self.state.playback_snapshot.current_track.as_ref()?;

        Some(PlayerViewModel {
            track_id: Some(current_track.track_id.clone()),
            title: current_track.title.clone(),
            artist: current_track.artist_name.clone(),
            status: self.state.playback_snapshot.status,
            position_ms: self.state.playback_snapshot.position_ms,
            duration_ms: current_track.duration_ms,
            artwork_path: self.state.artwork_path.clone(),
        })
    }

    pub(crate) fn build_library_view_model(&self) -> LibraryViewModel {
        let tracks = self.build_library_track_rows();
        let data = match self.state.library_query.group_by {
            LibraryGroupBy::Track => LibraryData::Track(TrackData {
                total_count: tracks.len(),
                visible_range: 0..tracks.len(),
                rows: tracks,
                sort_attribute: self.state.library_query.sort_attribute,
                sort_ascending: self.state.library_query.sort_ascending,
            }),
            LibraryGroupBy::Album => {
                if let Some(album_index) = self.state.selected_album_index {
                    let album = self.state.album_rows.get(album_index).cloned();
                    let album_tracks = album
                        .as_ref()
                        .map(|album| {
                            tracks
                                .iter()
                                .filter(|track| track.album == album.album_title)
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();

                    LibraryData::AlbumDetail(AlbumDetailViewModel {
                        album_index,
                        album,
                        tracks: album_tracks,
                    })
                } else {
                    LibraryData::Album(AlbumData {
                        total_count: self.state.album_rows.len(),
                        visible_range: 0..self.state.album_rows.len(),
                        rows: self.state.album_rows.clone(),
                        sort_attribute: self.state.album_sort_attribute,
                        sort_ascending: self.state.album_sort_ascending,
                    })
                }
            }
            LibraryGroupBy::Artist => LibraryData::Artist(ArtistData {
                total_count: self.state.artist_rows.len(),
                visible_range: 0..self.state.artist_rows.len(),
                rows: self.state.artist_rows.clone(),
            }),
        };

        LibraryViewModel {
            header: build_library_header(self.state.library_query.group_by),
            selected_track_id: self.state.selected_track_id.clone(),
            data,
        }
    }

    pub(crate) fn build_tracklist_view_model(&self) -> TracklistViewModel {
        let total_count = self.state.tracklist.as_ref().map_or(0, TrackList::len);
        let start = self.state.tracklist_preview_start.min(total_count);
        let end = start.saturating_add(self.state.tracklist_preview.len());

        TracklistViewModel {
            total_count,
            visible_range: start..end,
            rows: self.state.tracklist_preview.clone(),
        }
    }

    pub(crate) fn build_search_view_model(&self) -> SearchBarViewModel {
        SearchBarViewModel {
            query: self.state.library_query.search_query.clone(),
        }
    }

    pub(crate) fn build_tags_view_model(&self) -> TagsViewModel {
        TagsViewModel::default()
    }

    pub(crate) fn build_status_view_model(&self) -> StatusViewModel {
        StatusViewModel {
            last_error: self.state.last_error.clone(),
        }
    }

    fn build_library_track_rows(&self) -> Vec<TrackRowViewModel> {
        let current_track_id = self.state.playback_snapshot.selected_track_id.as_ref();
        let selected_track_id = self.state.selected_track_id.as_ref();

        self.state
            .library_rows
            .iter()
            .cloned()
            .map(|mut row| {
                row.is_selected = selected_track_id.is_some_and(|track_id| *track_id == row.id);
                row.is_current = current_track_id.is_some_and(|track_id| *track_id == row.id);
                row
            })
            .collect()
    }

    pub(crate) fn library_selection_signature(&self) -> (Option<TrackId>, Option<TrackId>) {
        (
            self.state.selected_track_id.clone(),
            self.state.playback_snapshot.selected_track_id.clone(),
        )
    }

    pub(crate) fn capture_result(&mut self, result: Result<(), crate::AppError>) -> bool {
        let previous = self.state.last_error.clone();
        match result {
            Ok(()) => self.state.last_error = None,
            Err(error) => self.state.last_error = Some(error.message),
        }
        self.state.last_error != previous
    }

    pub(crate) fn track_metadata(&self, key: super::TrackKey) -> Option<&super::TrackMetadata> {
        self.state.track_catalog.get(key.0)
    }

    pub(crate) fn track_id_for_key(
        &self,
        key: super::TrackKey,
    ) -> Result<TrackId, crate::AppError> {
        self.track_metadata(key)
            .map(|metadata| metadata.id.clone())
            .ok_or_else(|| crate::AppError::new(format!("unknown track key {}", key.0)))
    }
}
