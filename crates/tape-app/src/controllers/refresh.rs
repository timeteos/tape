use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;

use tape_catalog::BlobCacheStatus;
use tape_core::{
    AlbumId, TagQuery, Track, TrackFilter, TrackId, TrackQuery, TrackSort, TrackSource,
};

use crate::{
    AlbumDownloadStatus, AlbumViewModel, AppError, ArtistViewModel, LibraryGroupBy, TagViewModel,
    TrackAvailability, TrackRowViewModel, TracklistEntryViewModel,
};

use super::artwork::resolve_track_artwork_path;
use super::state::{LIBRARY_TRACK_BUFFER_LEN, LIBRARY_TRACK_PUBLISH_LEN, TRACKLIST_PREVIEW_LEN};
use super::util::{format_seconds, sort_albums};
use super::{AppController, tracklist_entry_kind};

impl AppController {
    pub(crate) async fn refresh_playback_state(&mut self) -> Result<(), AppError> {
        self.state.playback_snapshot = self.playback.snapshot().await?;
        self.sync_selection_to_playback();
        self.refresh_artwork_path().await
    }

    pub(crate) async fn refresh_library_rows(&mut self) -> Result<(), AppError> {
        let filter = self.library_track_filter();
        let total_count = self.catalog.count_tracks(filter.clone()).await?;
        let requested_range = self.state.requested_track_range.clone();
        let publish_range = self.library_track_publish_range(total_count);
        let page_len = self.library_track_page_len(&publish_range);
        let max_pages = self.library_track_max_pages(page_len);
        self.state
            .library_track_buffer
            .configure(total_count, page_len, max_pages);
        self.state
            .library_track_buffer
            .record_request(requested_range.clone());
        let desired_page_ranges = self
            .state
            .library_track_buffer
            .desired_page_ranges(&publish_range);
        let missing_page_ranges = self
            .state
            .library_track_buffer
            .missing_page_ranges(&desired_page_ranges);
        eprintln!(
            "[tape-app] library track buffer load requested={}..{} publish={}..{} missing={} pages={} total={} sort={:?} asc={}",
            requested_range.start,
            requested_range.end,
            publish_range.start,
            publish_range.end,
            format_ranges(&missing_page_ranges),
            format_ranges(&self.state.library_track_buffer.page_ranges()),
            total_count,
            self.state.library_query.sort_attribute,
            self.state.library_query.sort_ascending
        );

        for page_range in missing_page_ranges {
            let tracks = self
                .catalog
                .tracks(
                    TrackQuery::new()
                        .filter(filter.clone())
                        .sort(self.library_track_sort())
                        .sort_ascending(self.state.library_query.sort_ascending)
                        .limit(range_len_u32(&page_range)?)
                        .offset(range_start_u32(&page_range)?),
                )
                .await?;
            let rows = self.build_track_rows(tracks).await?;
            self.state
                .library_track_buffer
                .insert_page(page_range, rows);
        }
        self.state.library_track_buffer.prune_around(&publish_range);

        if total_count == 0 {
            self.state.selected_track_id = None;
        } else if let Some(selected_track_id) = self.state.selected_track_id.clone()
            && self
                .library_track_contains_id(filter.clone(), selected_track_id)
                .await?
        {
        } else {
            let playback_selected = self.state.playback_snapshot.selected_track_id.clone();
            self.state.selected_track_id = if let Some(track_id) = playback_selected
                && self
                    .library_track_contains_id(filter.clone(), track_id.clone())
                    .await?
            {
                Some(track_id)
            } else {
                self.state
                    .library_track_buffer
                    .rows_for_range(&publish_range)
                    .and_then(|rows| rows.first().map(|row| row.id.clone()))
            };
        }

        self.state.library_rows = self
            .state
            .library_track_buffer
            .rows_for_range(&publish_range)
            .unwrap_or_default();
        Ok(())
    }

    pub(crate) async fn refresh_album_rows(&mut self) -> Result<(), AppError> {
        let tracks = self.query_library_tracks().await?;
        if self.state.library_query.group_by == LibraryGroupBy::Album {
            self.state.library_rows = self.build_track_rows(tracks.clone()).await?;
            self.state.library_tracks = tracks.clone();
        }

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
        if let Some(selected_album_id) = self.state.selected_album_id.as_ref()
            && !self
                .state
                .album_rows
                .iter()
                .any(|album| album.album_id.as_ref() == Some(selected_album_id))
        {
            self.state.selected_album_id = None;
        }
        Ok(())
    }

    pub(crate) async fn refresh_artist_rows(&mut self) -> Result<(), AppError> {
        let tracks = self.query_library_tracks().await?;
        if self.state.library_query.group_by == LibraryGroupBy::Artist {
            self.state.library_rows = self.build_track_rows(tracks.clone()).await?;
            self.state.library_tracks = tracks.clone();
        }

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
        if let Some(selected_artist_id) = self.state.selected_artist_id.as_ref()
            && !self
                .state
                .artist_rows
                .iter()
                .any(|artist| &artist.artist_id == selected_artist_id)
        {
            self.state.selected_artist_id = None;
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

    pub(crate) async fn set_library_track_visible_range(
        &mut self,
        range: Range<usize>,
    ) -> Result<(), AppError> {
        self.state.requested_track_range = normalize_range(range);
        let publish_range =
            self.library_track_publish_range(self.state.library_track_buffer.total_count);
        self.state
            .library_track_buffer
            .record_request(self.state.requested_track_range.clone());
        let desired_page_ranges = self
            .state
            .library_track_buffer
            .desired_page_ranges(&publish_range);
        let missing_page_ranges = self
            .state
            .library_track_buffer
            .missing_page_ranges(&desired_page_ranges);
        let buffer_hit = self.state.library_track_buffer.total_count > 0
            && self.state.library_track_buffer.has_range(&publish_range)
            && missing_page_ranges.is_empty();
        let loaded_range = self.state.library_track_buffer.covered_range();
        eprintln!(
            "[tape-app] library track range request requested={}..{} publish={}..{} loaded={}..{} pages={} total={} buffer_hit={}",
            self.state.requested_track_range.start,
            self.state.requested_track_range.end,
            publish_range.start,
            publish_range.end,
            loaded_range.start,
            loaded_range.end,
            format_ranges(&self.state.library_track_buffer.page_ranges()),
            self.state.library_track_buffer.total_count,
            buffer_hit
        );
        if buffer_hit {
            return Ok(());
        }

        self.refresh_library_rows().await
    }

    pub(crate) async fn refresh_tags(&mut self) -> Result<(), AppError> {
        let selected = &self.state.library_query.selected_tags;
        self.state.tag_rows = self
            .catalog
            .tag_usage(TagQuery::new())
            .await?
            .into_iter()
            .map(|usage| {
                let is_selected = match selected {
                    None => true,
                    Some(set) => set.contains(&usage.tag.id),
                };
                TagViewModel {
                    id: usage.tag.id,
                    name: usage.tag.name,
                    last_used: usage.last_used,
                    track_count: usage.track_count,
                    selected: is_selected,
                }
            })
            .collect();
        Ok(())
    }

    async fn query_library_tracks(&self) -> Result<Vec<Track>, AppError> {
        Ok(self
            .catalog
            .tracks(TrackQuery::new().filter(self.library_track_filter()))
            .await?)
    }

    fn library_track_filter(&self) -> TrackFilter {
        let text_filter = if self.state.library_query.search_query.trim().is_empty() {
            None
        } else {
            Some(TrackFilter::text(&self.state.library_query.search_query))
        };

        let tag_filter = match &self.state.library_query.selected_tags {
            None => None,
            Some(set) if set.is_empty() => Some(TrackFilter::HasNoTags),
            Some(set) if set.len() == 1 => {
                Some(TrackFilter::HasTag(set.iter().next().unwrap().clone()))
            }
            Some(set) => Some(TrackFilter::HasAnyTag(set.iter().cloned().collect())),
        };

        match (text_filter, tag_filter) {
            (None, None) => TrackFilter::All,
            (Some(f), None) | (None, Some(f)) => f,
            (Some(a), Some(b)) => TrackFilter::And(vec![a, b]),
        }
    }

    async fn library_track_contains_id(
        &self,
        filter: TrackFilter,
        track_id: TrackId,
    ) -> Result<bool, AppError> {
        Ok(self
            .catalog
            .count_tracks(TrackFilter::and(vec![filter, TrackFilter::id(track_id)]))
            .await?
            > 0)
    }

    pub(crate) fn library_track_sort(&self) -> Vec<TrackSort> {
        match self.state.library_query.sort_attribute {
            crate::TrackSortAttribute::Title => vec![TrackSort::Title],
            crate::TrackSortAttribute::Album => vec![TrackSort::Album, TrackSort::TrackNumber],
            crate::TrackSortAttribute::Artist => {
                vec![TrackSort::Artist, TrackSort::Album, TrackSort::TrackNumber]
            }
            crate::TrackSortAttribute::Duration => vec![TrackSort::Duration],
        }
    }

    pub(crate) fn library_track_publish_range(&self, total_count: usize) -> Range<usize> {
        let requested = normalize_range(self.state.requested_track_range.clone());
        if total_count == 0 {
            return 0..0;
        }

        let requested_start = requested.start.min(total_count.saturating_sub(1));
        let requested_end = requested
            .end
            .max(requested_start.saturating_add(1))
            .min(total_count);
        let publish_len = LIBRARY_TRACK_PUBLISH_LEN
            .max(requested_end.saturating_sub(requested_start))
            .min(total_count);
        let mut start = (requested_start / LIBRARY_TRACK_PUBLISH_LEN) * LIBRARY_TRACK_PUBLISH_LEN;
        if start.saturating_add(publish_len) < requested_end {
            start = requested_end.saturating_sub(publish_len);
        }
        start = start.min(total_count.saturating_sub(publish_len));
        let end = start.saturating_add(publish_len).min(total_count);
        start..end
    }

    fn library_track_page_len(&self, publish_range: &Range<usize>) -> usize {
        LIBRARY_TRACK_PUBLISH_LEN.max(publish_range.len()).max(1)
    }

    fn library_track_max_pages(&self, page_len: usize) -> usize {
        LIBRARY_TRACK_BUFFER_LEN.div_ceil(page_len).max(2)
    }

    async fn build_track_row(&self, track: Track) -> Result<TrackRowViewModel, AppError> {
        let availability = self.track_availability(&track).await?;
        Ok(TrackRowViewModel {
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
        })
    }

    async fn build_track_rows(
        &self,
        tracks: Vec<Track>,
    ) -> Result<Vec<TrackRowViewModel>, AppError> {
        let mut rows = Vec::with_capacity(tracks.len());
        for track in tracks {
            rows.push(self.build_track_row(track).await?);
        }
        Ok(rows)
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
            let artwork_cache_dir = self.storage.artwork_cache_dir();
            resolve_track_artwork_path(&track.blob_id, &path, &artwork_cache_dir)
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

    #[allow(dead_code)]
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

fn normalize_range(range: Range<usize>) -> Range<usize> {
    range.start.min(range.end)..range.end.max(range.start)
}

fn range_len_u32(range: &Range<usize>) -> Result<u32, AppError> {
    u32::try_from(range.len()).map_err(|_| AppError::new("track range is too large"))
}

fn range_start_u32(range: &Range<usize>) -> Result<u32, AppError> {
    u32::try_from(range.start).map_err(|_| AppError::new("track range offset is too large"))
}

fn format_ranges(ranges: &[Range<usize>]) -> String {
    if ranges.is_empty() {
        return "[]".to_owned();
    }

    let mut formatted = String::from("[");
    for (index, range) in ranges.iter().enumerate() {
        if index > 0 {
            formatted.push_str(", ");
        }
        formatted.push_str(&format!("{}..{}", range.start, range.end));
    }
    formatted.push(']');
    formatted
}
