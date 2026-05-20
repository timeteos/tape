use std::collections::BTreeMap;
use std::path::PathBuf;

use tape_core::tracklist::TrackList;
use tape_core::{AlbumId, TrackId};

use crate::{
    AlbumData, AlbumDetailViewModel, AlbumViewModel, AppViewModel, ArtistAlbumViewModel,
    ArtistData, ArtistDetailViewModel, ArtistSectionViewModel, LibraryData, LibraryGroupBy,
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, SearchBarViewModel, StatusViewModel,
    TagsViewModel, TrackData, TrackRowViewModel, TracklistViewModel, View,
};

use super::{AppController, DirtyView, build_library_header};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ArtistAlbumKey {
    album_id: Option<AlbumId>,
    album_title: Option<String>,
}

struct ArtistAlbumAccumulator {
    album_id: Option<AlbumId>,
    album_title: String,
    artist_name: String,
    artwork_path: Option<PathBuf>,
    tracks: Vec<TrackRowViewModel>,
}

impl AppController {
    pub(crate) fn publish_if_changed(&mut self, dirty: DirtyView) {
        let dirty = if dirty.contains(View::Library)
            || dirty.contains(View::Replication)
            || dirty.contains(View::Status)
        {
            dirty.with_library_info()
        } else {
            dirty
        };

        let app_nodes = self.publishers.app_nodes();

        if dirty.contains(View::Player) {
            let player_view = self.build_player_view_model();
            if player_view != self.last_player_view {
                self.last_player_view = player_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.player.publish(player_view);
                }
            }
        }

        if dirty.contains(View::Library) {
            let library_view = self.build_library_view_model();
            if library_view != self.last_library_view {
                self.last_library_view = library_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.library.publish(library_view);
                }
            }
        }

        if dirty.contains(View::Tracklist) {
            let tracklist_view = self.build_tracklist_view_model();
            if tracklist_view != self.last_tracklist_view {
                self.last_tracklist_view = tracklist_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.tracklist.publish(tracklist_view);
                }
            }
        }

        if dirty.contains(View::Search) {
            let search_view = self.build_search_view_model();
            if search_view != self.last_search_view {
                self.last_search_view = search_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.search.publish(search_view);
                }
            }
        }

        if dirty.contains(View::Tags) {
            let tags_view = self.build_tags_view_model();
            if tags_view != self.last_tags_view {
                self.last_tags_view = tags_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.tags.publish(tags_view);
                }
            }
        }

        if dirty.contains(View::Status) {
            let status_view = self.build_status_view_model();
            if status_view != self.last_status_view {
                self.last_status_view = status_view.clone();
                self.publishers.publish_status(status_view);
            }
        }

        if dirty.contains(View::Replication) {
            let replication_view = self.build_replication_view_model();
            if replication_view != self.last_replication_view {
                self.last_replication_view = replication_view.clone();
                self.publishers.publish_replication(replication_view);
            }
        }

        if dirty.contains(View::LibraryInfo) {
            let library_info_view = self.build_library_info_view_model();
            if library_info_view != self.last_library_info_view {
                self.last_library_info_view = library_info_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.library_info.publish(library_info_view);
                }
            }
        }

        if dirty == DirtyView::all() {
            let home_view = self.build_home_view_model();
            if home_view != self.last_home_view {
                self.last_home_view = home_view.clone();
                if let Some(app_nodes) = &app_nodes {
                    app_nodes.root.publish(home_view);
                }
            }
        }
    }

    pub(crate) fn build_home_view_model(&self) -> AppViewModel {
        let mut library_info = self.last_library_info_view.clone();
        library_info.last_error = self
            .last_status_view
            .last_error
            .clone()
            .or_else(|| self.last_replication_view.last_error.clone());
        library_info.replication = self.last_replication_view.clone();

        AppViewModel {
            player: self.last_player_view.clone(),
            library: self.last_library_view.clone(),
            tracklist: self.last_tracklist_view.clone(),
            search: self.last_search_view.clone(),
            tags: self.last_tags_view.clone(),
            library_info,
        }
    }

    pub(crate) fn build_player_view_model(&self) -> Option<PlayerViewModel> {
        let current_track = self.state.playback_snapshot.current_track.as_ref()?;

        Some(PlayerViewModel {
            track_id: Some(current_track.track_id.clone()),
            title: current_track.title.clone(),
            artist: current_track.artist_name.clone(),
            album: self
                .state
                .library_rows
                .iter()
                .find(|row| row.id == current_track.track_id)
                .map(|row| row.album.clone()),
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
                total_count: self.library_track_total_count(),
                visible_range: {
                    let visible_range = self.library_track_visible_range();
                    eprintln!(
                        "[tape-app] publish library track data visible={}..{} rows={} total={} loaded={}..{} pages={:?}",
                        visible_range.start,
                        visible_range.end,
                        tracks.len(),
                        self.library_track_total_count(),
                        self.state.library_track_buffer.covered_range().start,
                        self.state.library_track_buffer.covered_range().end,
                        self.state.library_track_buffer.page_ranges()
                    );
                    visible_range
                },
                rows: tracks,
                sort_attribute: self.state.library_query.sort_attribute,
                sort_ascending: self.state.library_query.sort_ascending,
            }),
            LibraryGroupBy::Album => {
                if let Some(album_id) = self.state.selected_album_id.as_ref() {
                    let album = self
                        .state
                        .album_rows
                        .iter()
                        .find(|album| album.album_id.as_ref() == Some(album_id))
                        .cloned();
                    let album_tracks = album
                        .as_ref()
                        .map(|album| {
                            let mut album_tracks = tracks
                                .iter()
                                .filter(|track| track.album == album.album_title)
                                .cloned()
                                .collect::<Vec<_>>();
                            album_tracks.sort_by(|left, right| {
                                left.disc_number
                                    .unwrap_or(1)
                                    .cmp(&right.disc_number.unwrap_or(1))
                                    .then_with(|| left.track_number.cmp(&right.track_number))
                                    .then_with(|| left.title.cmp(&right.title))
                            });
                            album_tracks
                        })
                        .unwrap_or_default();

                    LibraryData::AlbumDetail(AlbumDetailViewModel {
                        album_id: Some(album_id.clone()),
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
            LibraryGroupBy::Artist => {
                if let Some(artist_id) = self.state.selected_artist_id.as_ref() {
                    LibraryData::ArtistDetail(self.build_artist_detail_view_model(artist_id))
                } else {
                    LibraryData::Artist(ArtistData {
                        total_count: self.state.artist_rows.len(),
                        visible_range: 0..self.state.artist_rows.len(),
                        rows: self.state.artist_rows.clone(),
                    })
                }
            }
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
        TagsViewModel {
            tags: self.state.tag_rows.clone(),
            has_active_filter: self.state.library_query.selected_tags.is_some(),
        }
    }

    pub(crate) fn build_status_view_model(&self) -> StatusViewModel {
        StatusViewModel {
            last_error: self.state.last_error.clone(),
        }
    }

    pub(crate) fn build_replication_view_model(&self) -> crate::ReplicationViewModel {
        self.state.replication.clone()
    }

    pub(crate) fn build_library_info_view_model(&self) -> LibraryInfoViewModel {
        LibraryInfoViewModel {
            device_name: self.device_name.clone(),
            device_id: self.device_id.clone(),
            library_name: self.library_name.clone(),
            is_main_node: self.state.is_main_node,
            local_storage_bytes: self.state.library_local_storage_bytes,
            database_path: self.storage.catalog_db_path().unwrap_or_default(),
            files_path: self.storage.blob_root(),
            last_error: self
                .state
                .last_error
                .clone()
                .or_else(|| self.state.replication.last_error.clone()),
            replication: self.state.replication.clone(),
        }
    }

    fn build_library_track_rows(&self) -> Vec<TrackRowViewModel> {
        let current_track_id = self.state.playback_snapshot.selected_track_id.as_ref();
        let selected_track_id = self.state.selected_track_id.as_ref();
        let publish_range = self.library_track_visible_range();

        let rows = if self.state.library_query.group_by != LibraryGroupBy::Track
            && !self.state.library_rows.is_empty()
        {
            self.state.library_rows.clone()
        } else if self.state.library_track_buffer.total_count == 0
            && !self.state.library_rows.is_empty()
        {
            self.state.library_rows.clone()
        } else {
            self.state
                .library_track_buffer
                .rows_for_range(&publish_range)
                .unwrap_or_default()
        };

        rows.into_iter()
            .map(|mut row| {
                row.is_selected = selected_track_id.is_some_and(|track_id| *track_id == row.id);
                row.is_current = current_track_id.is_some_and(|track_id| *track_id == row.id);
                row
            })
            .collect()
    }

    fn library_track_total_count(&self) -> usize {
        if self.state.library_track_buffer.total_count == 0 && !self.state.library_rows.is_empty() {
            self.state.library_rows.len()
        } else {
            self.state.library_track_buffer.total_count
        }
    }

    fn library_track_visible_range(&self) -> std::ops::Range<usize> {
        if self.state.library_track_buffer.total_count == 0 && !self.state.library_rows.is_empty() {
            0..self.state.library_rows.len()
        } else {
            self.library_track_publish_range(self.state.library_track_buffer.total_count)
        }
    }

    fn build_artist_detail_view_model(
        &self,
        artist_id: &tape_core::ArtistId,
    ) -> ArtistDetailViewModel {
        let artist = self
            .state
            .artist_rows
            .iter()
            .find(|artist| &artist.artist_id == artist_id)
            .cloned();
        let Some(artist_view) = artist.as_ref() else {
            return ArtistDetailViewModel {
                artist_id: Some(artist_id.clone()),
                artist,
                sections: ArtistSectionViewModel::default(),
            };
        };

        let rows_by_id = self
            .build_library_track_rows()
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect::<BTreeMap<_, _>>();
        let mut album_sections = BTreeMap::<ArtistAlbumKey, ArtistAlbumAccumulator>::new();
        let mut loose_tracks = Vec::new();

        for track in self
            .state
            .library_tracks
            .iter()
            .filter(|track| track.artist_id == artist_view.artist_id)
        {
            let Some(row) = rows_by_id.get(&track.id).cloned() else {
                continue;
            };

            let has_album = track.album_id.is_some() || track.album_title.is_some();
            if !has_album {
                loose_tracks.push(row);
                continue;
            }

            let key = ArtistAlbumKey {
                album_id: track.album_id.clone(),
                album_title: track.album_title.clone(),
            };
            let entry = album_sections
                .entry(key)
                .or_insert_with(|| ArtistAlbumAccumulator {
                    album_id: track.album_id.clone(),
                    album_title: track
                        .album_title
                        .clone()
                        .unwrap_or_else(|| "Unknown Album".to_owned()),
                    artist_name: track.artist_name.clone(),
                    artwork_path: self
                        .find_album_view_for_track(
                            track.album_id.as_ref(),
                            track.album_title.as_deref(),
                        )
                        .and_then(|album| album.artwork_path.clone()),
                    tracks: Vec::new(),
                });
            entry.tracks.push(row);
        }

        let mut albums = album_sections
            .into_values()
            .map(|mut section| {
                sort_track_rows_for_album(&mut section.tracks);
                let track_count = section.tracks.len();
                let track_ids = section
                    .tracks
                    .iter()
                    .map(|track| track.id.clone())
                    .collect::<Vec<_>>();
                let download_status = crate::AlbumDownloadStatus::from_track_availabilities(
                    section.tracks.iter().map(|track| track.availability),
                );
                ArtistAlbumViewModel {
                    album: AlbumViewModel {
                        album_id: section.album_id,
                        album_title: section.album_title,
                        artist_name: section.artist_name,
                        artwork_path: section.artwork_path,
                        track_count,
                        track_ids,
                        download_status,
                    },
                    tracks: section.tracks,
                }
            })
            .collect::<Vec<_>>();
        albums.sort_by(|left, right| {
            left.album
                .album_title
                .cmp(&right.album.album_title)
                .then_with(|| left.album.artist_name.cmp(&right.album.artist_name))
        });
        sort_track_rows_for_album(&mut loose_tracks);

        ArtistDetailViewModel {
            artist_id: Some(artist_id.clone()),
            artist,
            sections: ArtistSectionViewModel {
                albums,
                loose_tracks,
            },
        }
    }

    fn find_album_view_for_track(
        &self,
        album_id: Option<&AlbumId>,
        album_title: Option<&str>,
    ) -> Option<&AlbumViewModel> {
        self.state
            .album_rows
            .iter()
            .find(|album| match (album.album_id.as_ref(), album_id) {
                (Some(left), Some(right)) => left == right,
                _ => album_title.is_some_and(|title| album.album_title == title),
            })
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

fn sort_track_rows_for_album(tracks: &mut [TrackRowViewModel]) {
    tracks.sort_by(|left, right| {
        left.disc_number
            .unwrap_or(1)
            .cmp(&right.disc_number.unwrap_or(1))
            .then_with(|| left.track_number.cmp(&right.track_number))
            .then_with(|| left.title.cmp(&right.title))
    });
}
