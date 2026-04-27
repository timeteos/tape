use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use tape_catalog::BlobCacheStatus;
use tape_core::{AlbumId, TagQuery, Track, TrackFilter, TrackId, TrackQuery, TrackSource};

use crate::{
    AlbumDownloadStatus, AlbumViewModel, AppError, ArtistViewModel, LibraryGroupBy, TagViewModel,
    TrackAvailability, TrackRowViewModel, TracklistEntryViewModel,
};

use super::artwork::resolve_track_artwork_path;
use super::state::TRACKLIST_PREVIEW_LEN;
use super::util::{format_seconds, sort_albums, sort_tracks};
use super::{AppController, build_track_lookup, tracklist_entry_kind};

impl AppController {
    pub(crate) async fn refresh_playback_state(&mut self) -> Result<(), AppError> {
        self.state.playback_snapshot = self.playback.snapshot().await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await
    }

    pub(crate) async fn refresh_library_rows(&mut self) -> Result<(), AppError> {
        let all_tracks = self.catalog.list_tracks().await?;
        self.state.library_local_storage_bytes =
            self.local_storage_size_for_tracks(&all_tracks).await?;
        let (track_catalog, track_keys_by_id) = build_track_lookup(&all_tracks);
        self.state.track_catalog = track_catalog;
        self.state.track_keys_by_id = track_keys_by_id;

        let mut tracks = self.query_library_tracks().await?;
        sort_tracks(
            &mut tracks,
            self.state.library_query.sort_attribute,
            self.state.library_query.sort_ascending,
        );

        let playback_selected = self.state.playback_snapshot.selected_track_id.clone();
        self.state.selected_track_id = self
            .state
            .selected_track_id
            .clone()
            .filter(|track_id| tracks.iter().any(|track| track.id == *track_id))
            .or(playback_selected
                .filter(|track_id| tracks.iter().any(|track| track.id == *track_id)))
            .or_else(|| tracks.first().map(|track| track.id.clone()));

        self.state.library_tracks = tracks.clone();

        let mut rows = Vec::with_capacity(tracks.len());
        for track in tracks {
            let availability = self.track_availability(&track).await?;
            rows.push(TrackRowViewModel {
                id: track.id,
                title: track.title,
                album: track.album_title.unwrap_or_else(|| "-".to_owned()),
                artist: track.artist_name,
                disc_number: track.disc_number,
                track_number: track.track_number,
                duration_label: track
                    .duration_seconds
                    .map(|value| format_seconds(u64::from(value)))
                    .unwrap_or_else(|| "--:--".to_owned()),
                availability,
                tags: track.tags,
                is_selected: false,
                is_current: false,
            });
        }

        self.state.library_rows = rows;
        Ok(())
    }

    pub(crate) async fn refresh_album_rows(&mut self) -> Result<(), AppError> {
        let tracks = self.query_library_tracks().await?;

        let mut album_map: BTreeMap<
            String,
            (
                Option<AlbumId>,
                String,
                String,
                Track,
                usize,
                Vec<TrackId>,
                Vec<TrackAvailability>,
            ),
        > = BTreeMap::new();
        for track in &tracks {
            let key = track
                .album_id
                .as_ref()
                .map(|id| id.0.clone())
                .unwrap_or_else(|| track.album_title.as_deref().unwrap_or("-").to_lowercase());

            let entry = album_map.entry(key).or_insert_with(|| {
                (
                    track.album_id.clone(),
                    track.album_title.clone().unwrap_or_else(|| "-".to_owned()),
                    track.artist_name.clone(),
                    track.clone(),
                    0,
                    Vec::new(),
                    Vec::new(),
                )
            });
            entry.4 += 1;
            entry.5.push(track.id.clone());
            entry.6.push(self.track_availability(track).await?);
        }

        let mut albums = Vec::with_capacity(album_map.len());
        for (
            _key,
            (
                album_id,
                album_title,
                artist_name,
                track,
                track_count,
                track_ids,
                track_availabilities,
            ),
        ) in album_map
        {
            let artwork_path = self.resolve_artwork_for_track(&track).await?;
            albums.push(AlbumViewModel {
                album_id,
                album_title,
                artist_name,
                artwork_path,
                track_count,
                track_ids,
                download_status: AlbumDownloadStatus::from_track_availabilities(
                    track_availabilities,
                ),
            });
        }

        sort_albums(
            &mut albums,
            self.state.album_sort_attribute,
            self.state.album_sort_ascending,
        );

        self.state.album_rows = albums;
        if let Some(idx) = self.state.selected_album_index {
            if idx >= self.state.album_rows.len() {
                self.state.selected_album_index = None;
            }
        }
        Ok(())
    }

    pub(crate) async fn refresh_artist_rows(&mut self) -> Result<(), AppError> {
        let tracks = self.query_library_tracks().await?;

        let mut artist_map: BTreeMap<tape_core::ArtistId, (ArtistViewModel, BTreeSet<String>)> =
            BTreeMap::new();
        for track in tracks {
            let entry = artist_map
                .entry(track.artist_id.clone())
                .or_insert_with(|| {
                    (
                        ArtistViewModel {
                            artist_id: track.artist_id.clone(),
                            artist_name: track.artist_name.clone(),
                            album_count: 0,
                            track_count: 0,
                        },
                        BTreeSet::new(),
                    )
                });

            entry.0.track_count += 1;
            if let Some(album_key) = track
                .album_id
                .as_ref()
                .map(|id| id.0.clone())
                .or_else(|| track.album_title.clone())
            {
                entry.1.insert(album_key);
            }
        }

        let rows = artist_map.into_values().collect::<Vec<_>>();
        let mut rows = rows
            .into_iter()
            .map(|(mut artist, albums)| {
                artist.album_count = albums.len();
                artist
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| left.artist_name.cmp(&right.artist_name));
        self.state.artist_rows = rows;
        if let Some(idx) = self.state.selected_artist_index {
            if idx >= self.state.artist_rows.len() {
                self.state.selected_artist_index = None;
            }
        }
        Ok(())
    }

    pub(crate) async fn refresh_active_library_projection(&mut self) -> Result<(), AppError> {
        let tracks = self.refresh_library_rows().await;
        let grouped = match self.state.library_query.group_by {
            LibraryGroupBy::Track => Ok(()),
            LibraryGroupBy::Album => self.refresh_album_rows().await,
            LibraryGroupBy::Artist => self.refresh_artist_rows().await,
        };

        tracks.and(grouped)
    }

    pub(crate) async fn refresh_tags(&mut self) -> Result<(), AppError> {
        self.state.tag_rows = self
            .catalog
            .tag_usage(TagQuery::new())
            .await?
            .into_iter()
            .map(|usage| TagViewModel {
                id: usage.tag.id,
                name: usage.tag.name,
                last_used: usage.last_used,
                track_count: usage.track_count,
            })
            .collect();
        Ok(())
    }

    async fn query_library_tracks(&self) -> Result<Vec<Track>, AppError> {
        let filter = if self.state.library_query.search_query.trim().is_empty() {
            TrackFilter::All
        } else {
            TrackFilter::text(&self.state.library_query.search_query)
        };
        Ok(self
            .catalog
            .tracks(TrackQuery::new().filter(filter))
            .await?)
    }

    pub(crate) async fn resolve_artwork_for_track(
        &self,
        track: &Track,
    ) -> Result<Option<PathBuf>, AppError> {
        if let Some(blob_id) = &track.cover_art {
            let linked_cover_path = self
                .catalog
                .blob_entry(blob_id)
                .await?
                .and_then(|entry| entry.local_path)
                .filter(|path| path.exists());

            if linked_cover_path.is_some() {
                return Ok(linked_cover_path);
            }
        }

        let audio_path = self.local_track_path(track).await?;
        Ok(audio_path.and_then(|path| {
            resolve_track_artwork_path(&track.blob_id, &path, &self.artwork_cache_dir)
        }))
    }

    async fn local_track_path(&self, track: &Track) -> Result<Option<PathBuf>, AppError> {
        let local_path = match &track.source {
            TrackSource::LocalFile { path } => Some(path.clone()),
            TrackSource::CachedBlob { .. }
            | TrackSource::RemoteBlob { .. }
            | TrackSource::Missing => self
                .catalog
                .blob_entry(&track.blob_id)
                .await?
                .and_then(|entry| entry.local_path),
        };

        Ok(local_path.filter(|path| path.exists()))
    }

    async fn local_storage_size_for_tracks(&self, tracks: &[Track]) -> Result<u64, AppError> {
        let mut total = 0_u64;
        let mut seen_paths = BTreeSet::new();

        for track in tracks {
            let Some(path) = self.local_track_path(track).await? else {
                continue;
            };
            if !seen_paths.insert(path.clone()) {
                continue;
            }
            total =
                total.saturating_add(path.metadata().map(|metadata| metadata.len()).unwrap_or(0));
        }

        Ok(total)
    }

    pub(crate) async fn refresh_tracklist_preview(&mut self) -> Result<(), AppError> {
        let Some(tracklist) = &self.state.tracklist else {
            self.state.tracklist_preview.clear();
            return Ok(());
        };

        let start_index = self
            .state
            .tracklist_preview_start
            .min(tracklist.len().saturating_sub(1));

        self.state.tracklist_preview_start = start_index;
        self.state.tracklist_preview = tracklist
            .preview(start_index, TRACKLIST_PREVIEW_LEN)
            .into_iter()
            .map(|entry| {
                let metadata = self.track_metadata(entry.track);
                TracklistEntryViewModel {
                    id: metadata
                        .map(|metadata| metadata.id.clone())
                        .unwrap_or_else(|| TrackId::from("<missing>")),
                    title: metadata
                        .map(|metadata| metadata.title.clone())
                        .unwrap_or_else(|| "<missing>".to_owned()),
                    artist: metadata
                        .map(|metadata| metadata.artist.clone())
                        .unwrap_or_else(|| "-".to_owned()),
                    kind: tracklist_entry_kind(entry.position),
                    position: entry.position,
                }
            })
            .collect();

        Ok(())
    }

    async fn track_availability(&self, track: &Track) -> Result<TrackAvailability, AppError> {
        let blob_entry = self.catalog.blob_entry(&track.blob_id).await?;

        if let Some(entry) = blob_entry {
            return Ok(match entry.status {
                BlobCacheStatus::Present => {
                    if self.local_track_path(track).await?.is_some() {
                        TrackAvailability::ReadyLocal
                    } else {
                        TrackAvailability::Missing
                    }
                }
                BlobCacheStatus::Downloading => TrackAvailability::Downloading,
                BlobCacheStatus::Missing => TrackAvailability::Missing,
            });
        }

        Ok(match &track.source {
            TrackSource::LocalFile { path } if path.exists() => TrackAvailability::ReadyLocal,
            TrackSource::LocalFile { .. } => TrackAvailability::Missing,
            TrackSource::RemoteBlob { .. } => TrackAvailability::RemoteOnly,
            TrackSource::CachedBlob { .. } | TrackSource::Missing => TrackAvailability::Missing,
        })
    }

    pub(crate) async fn refresh_artwork_path(&mut self) -> Result<(), AppError> {
        let Some(track_id) = self
            .state
            .playback_snapshot
            .current_track
            .as_ref()
            .map(|track| track.track_id.clone())
        else {
            self.state.artwork_path = None;
            return Ok(());
        };

        let Some(track) = self.catalog.track(&track_id).await? else {
            self.state.artwork_path = None;
            return Ok(());
        };

        self.state.artwork_path = self.resolve_artwork_for_track(&track).await?;
        Ok(())
    }

    pub(crate) fn sync_selection_to_playback(&mut self) {
        if let Some(track_id) = &self.state.playback_snapshot.selected_track_id {
            self.state.selected_track_id = Some(track_id.clone());
        }
    }
}
