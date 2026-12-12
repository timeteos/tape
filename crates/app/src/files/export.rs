//! Snapshotting catalog metadata and locating local files for the platform exporter.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tape_core::{ArtistId, TagQuery, TrackFilter, TrackId, TrackQuery, TrackSort};

use crate::commands::ExportScope;
use crate::files::importer::{
    ExportArtist, ExportLayout, ExportPlaylist, ExportProgress, ExportReport, ExportTags,
    ExportTrack, Importer,
};
use crate::state::app::AppState;
use crate::{AppError, AppResult, TapeApp};

static DRAG_EXPORT_RUN: AtomicU64 = AtomicU64::new(1);

/// Maximum tracks and bytes copied synchronously for an outbound OS drag.
/// Larger selections should use right-click `Export…`, which runs in the
/// background with a progress indicator.
const MAX_DRAG_EXPORT_TRACKS: usize = 50;
const MAX_DRAG_EXPORT_BYTES: u64 = 256 * 1024 * 1024;

impl TapeApp {
    /// Export the open library, reporting progress from the app's worker threads.
    pub async fn export_library(
        &self,
        folder: PathBuf,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
    ) -> AppResult<ExportReport> {
        self.export_scope(ExportScope::Library, folder, progress)
            .await
    }

    /// Export `scope` into `folder`, reporting progress from the app's worker threads.
    pub async fn export_scope(
        &self,
        scope: ExportScope,
        folder: PathBuf,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
    ) -> AppResult<ExportReport> {
        let state = self.app_state()?;
        let importer = self.exporter()?;
        let files_path = self.inner.config.files_path.clone();
        self.on_app_runtime(async move {
            if inside(&folder, &files_path) {
                return Err(AppError::Invalid(
                    "Choose a folder outside the app's own files".into(),
                ));
            }
            let (tracks, playlists, artists, layout) = snapshot_scope(&state, scope, false).await?;
            run_export(
                importer, tracks, playlists, artists, layout, folder, progress,
            )
            .await
        })
        .await
    }

    /// Stage tagged copies for an outbound OS file drag into the app's managed
    /// drag-export scratch directory (pruned during the session and emptied on
    /// startup). Refuses oversized selections so the UI stays responsive.
    pub async fn export_for_drag(&self, scope: ExportScope) -> AppResult<ExportReport> {
        let state = self.app_state()?;
        let importer = self.exporter()?;
        let scratch = self.inner.config.drag_export_scratch();
        self.on_app_runtime(async move {
            let (tracks, playlists, artists, layout) = snapshot_scope(&state, scope, true).await?;
            let run_id = DRAG_EXPORT_RUN.fetch_add(1, Ordering::Relaxed);
            let keep_prev = run_id.saturating_sub(1);
            let staging = scratch.join(format!("drag-{run_id}"));
            let prune_scratch = scratch.clone();
            let _ = tokio::task::spawn_blocking(move || {
                prune_old_drag_runs(&prune_scratch, keep_prev);
            })
            .await;
            tokio::fs::create_dir_all(&staging)
                .await
                .map_err(|error| AppError::Failed(error.to_string()))?;
            let report = run_export(
                importer,
                tracks,
                playlists,
                artists,
                layout,
                staging.clone(),
                |_| {},
            )
            .await;
            match &report {
                Ok(report) if report.items.is_empty() => {
                    let _ = tokio::fs::remove_dir_all(&staging).await;
                }
                Err(_) => {
                    let _ = tokio::fs::remove_dir_all(&staging).await;
                }
                _ => {}
            }
            report
        })
        .await
    }

    fn exporter(&self) -> AppResult<Arc<dyn Importer>> {
        self.inner
            .services
            .importer
            .clone()
            .ok_or(AppError::Unavailable(
                "Exporting is unavailable on this device",
            ))
    }
}

/// Remove older `drag-*` folders from `scratch`, keeping `keep_run` (if > 0)
/// so a receiver still copying from the previous drag is not interrupted.
fn prune_old_drag_runs(scratch: &Path, keep_run: u64) {
    let Ok(entries) = std::fs::read_dir(scratch) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(run) = name
            .strip_prefix("drag-")
            .and_then(|n| n.parse::<u64>().ok())
        else {
            continue;
        };
        if keep_run == 0 || run < keep_run {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

async fn run_export(
    importer: Arc<dyn Importer>,
    tracks: Vec<ExportTrack>,
    playlists: Vec<ExportPlaylist>,
    artists: Vec<ExportArtist>,
    layout: ExportLayout,
    folder: PathBuf,
    progress: impl Fn(ExportProgress) + Send + Sync + 'static,
) -> AppResult<ExportReport> {
    tokio::task::spawn_blocking(move || {
        importer.export(&folder, tracks, playlists, artists, layout, &progress)
    })
    .await
    .map_err(|error| AppError::Failed(error.to_string()))?
    .map_err(|error| AppError::Failed(error.to_string()))
}

async fn snapshot_scope(
    state: &AppState,
    scope: ExportScope,
    enforce_drag_limits: bool,
) -> AppResult<(
    Vec<ExportTrack>,
    Vec<ExportPlaylist>,
    Vec<ExportArtist>,
    ExportLayout,
)> {
    let library = &state.library;
    match scope {
        ExportScope::Library => {
            let rows = library.catalog.tracks(TrackQuery::new()).await?;
            let tracks = locate_tracks(state, rows, enforce_drag_limits).await?;
            let mut playlists = Vec::new();
            for tag in library.catalog.tags(TagQuery::new()).await? {
                let query = TrackQuery::new()
                    .filter(TrackFilter::has_tag(tag.id))
                    .sort([TrackSort::TagOrder]);
                let image = library.files.locate(tag.image.0).await?;
                playlists.push(ExportPlaylist {
                    image,
                    description: tag.description,
                    name: tag.display_name,
                    tracks: library.catalog.track_ids(query).await?,
                });
            }
            let artists = locate_artists(state, None).await?;
            Ok((tracks, playlists, artists, ExportLayout::Structured))
        }
        ExportScope::Tracks(ids) => {
            let mut seen = HashSet::new();
            let ordered: Vec<TrackId> = ids
                .into_iter()
                .filter(|id| seen.insert(id.clone()))
                .collect();
            if ordered.is_empty() {
                return Ok((Vec::new(), Vec::new(), Vec::new(), ExportLayout::Flat));
            }
            let rows = library
                .catalog
                .tracks(TrackQuery::new().filter(TrackFilter::Ids(ordered.clone())))
                .await?;
            let mut by_id: HashMap<TrackId, _> =
                rows.into_iter().map(|row| (row.id.clone(), row)).collect();
            let sorted_rows: Vec<_> = ordered
                .into_iter()
                .filter_map(|id| by_id.remove(&id))
                .collect();
            let tracks = locate_tracks(state, sorted_rows, enforce_drag_limits).await?;
            Ok((tracks, Vec::new(), Vec::new(), ExportLayout::Flat))
        }
        ExportScope::Albums(ids) => {
            if ids.is_empty() {
                return Ok((Vec::new(), Vec::new(), Vec::new(), ExportLayout::Albums));
            }
            let query = TrackQuery::new().filter(TrackFilter::Albums(ids)).sort([
                TrackSort::Album,
                TrackSort::TrackNumber,
                TrackSort::Title,
            ]);
            let rows = library.catalog.tracks(query).await?;
            let tracks = locate_tracks(state, rows, enforce_drag_limits).await?;
            Ok((tracks, Vec::new(), Vec::new(), ExportLayout::Albums))
        }
        ExportScope::Artists(ids) => {
            if ids.is_empty() {
                return Ok((Vec::new(), Vec::new(), Vec::new(), ExportLayout::Structured));
            }
            let wanted: HashSet<ArtistId> = ids.iter().cloned().collect();
            let query = TrackQuery::new().filter(TrackFilter::Artists(ids)).sort([
                TrackSort::Artist,
                TrackSort::Album,
                TrackSort::TrackNumber,
                TrackSort::Title,
            ]);
            let rows = library.catalog.tracks(query).await?;
            let tracks = locate_tracks(state, rows, enforce_drag_limits).await?;
            let artists = locate_artists(state, Some(&wanted)).await?;
            Ok((tracks, Vec::new(), artists, ExportLayout::Structured))
        }
        ExportScope::Tag(tag_id) => {
            let tag = library
                .catalog
                .tag(&tag_id)
                .await?
                .ok_or_else(|| AppError::Invalid("Tag no longer exists".into()))?;
            let query = TrackQuery::new()
                .filter(TrackFilter::has_tag(tag.id))
                .sort([TrackSort::TagOrder]);
            let rows = library.catalog.tracks(query).await?;
            let track_ids: Vec<TrackId> = rows.iter().map(|track| track.id.clone()).collect();
            let tracks = locate_tracks(state, rows, enforce_drag_limits).await?;
            let image = library.files.locate(tag.image.0).await?;
            let playlist = ExportPlaylist {
                image,
                description: tag.description,
                name: tag.display_name,
                tracks: track_ids,
            };
            Ok((tracks, vec![playlist], Vec::new(), ExportLayout::TagFolder))
        }
    }
}

/// The artists with a photo or a banner (only `only`, if given) and the
/// photos' files on this device.
async fn locate_artists(
    state: &AppState,
    only: Option<&HashSet<ArtistId>>,
) -> AppResult<Vec<ExportArtist>> {
    let library = &state.library;
    let mut artists = Vec::new();
    for (artist, images) in library.catalog.artists_with_images().await? {
        if only.is_some_and(|only| !only.contains(&artist.id)) {
            continue;
        }
        let image = match images.image {
            Some(blob) => library.files.locate(blob).await?,
            None => None,
        };
        let banner = match images.banner {
            Some(blob) => library.files.locate(blob).await?,
            None => None,
        };
        if image.is_some() || banner.is_some() {
            artists.push(ExportArtist {
                name: artist.name,
                image,
                banner,
            });
        }
    }
    Ok(artists)
}

async fn locate_tracks(
    state: &AppState,
    rows: Vec<tape_catalog::Track>,
    enforce_drag_limits: bool,
) -> AppResult<Vec<ExportTrack>> {
    let library = &state.library;
    let mut tracks = Vec::with_capacity(rows.len());
    let mut local_count = 0usize;
    let mut total_bytes = 0u64;
    for track in rows {
        let audio = library.files.locate(track.blob_id).await?;
        if enforce_drag_limits && let Some(audio) = &audio {
            local_count += 1;
            if local_count > MAX_DRAG_EXPORT_TRACKS {
                return Err(AppError::Invalid(format!(
                    "Too many tracks to drag out ({MAX_DRAG_EXPORT_TRACKS} track limit). Right-click and choose Export… instead."
                )));
            }
            if let Ok(meta) = std::fs::metadata(audio) {
                total_bytes = total_bytes.saturating_add(meta.len());
                if total_bytes > MAX_DRAG_EXPORT_BYTES {
                    return Err(AppError::Invalid(
                        "Selection is too large to drag out (256 MB limit). Right-click and choose Export… instead."
                            .into(),
                    ));
                }
            }
        }
        let cover = match (audio.is_some(), track.cover_art) {
            (true, Some(blob)) => library.files.locate(blob).await?,
            _ => None,
        };
        tracks.push(ExportTrack {
            id: track.id,
            audio,
            duration_seconds: track.duration_seconds,
            tags: ExportTags {
                title: track.title,
                artist: track.artist,
                album: track.album,
                album_artist: track.album_artist,
                artist_sort_name: track.artist_sort_name,
                album_artist_sort_name: track.album_artist_sort_name,
                lyrics: track.lyrics,
                timed_lyrics: track.timed_lyrics,
                track_number: track.track_number,
                disc_number: track.disc_number,
                year: track.year,
                cover,
                loudness: track.loudness,
            },
        });
    }
    Ok(tracks)
}

fn inside(path: &Path, parent: &Path) -> bool {
    match (path.canonicalize(), parent.canonicalize()) {
        (Ok(path), Ok(parent)) => path.starts_with(parent),
        _ => false,
    }
}
