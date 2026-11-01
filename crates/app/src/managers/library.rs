use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, Catalog, CatalogConfig};
use tape_core::legacy::TrackRegistration;
use tape_core::{BlobId, DeviceId, NodeId, TrackId};
use tape_import::{ImportPlan, ImportScanProgress};

use crate::library_storage::{ArtworkImageFormat, LibraryStorageService};
use crate::{AppError, AppResult};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryInfo {
    pub id: u64,
    pub name: String,
    pub created_at: SystemTime,
    pub db_path: PathBuf,
    pub last_synced: Option<SystemTime>,
}

#[derive(Clone)]
pub struct Library {
    pub info: LibraryInfo,
    pub(crate) catalog: Catalog,
    storage: Arc<dyn LibraryStorageService>,
}

impl Library {
    pub(crate) fn new(
        info: LibraryInfo,
        catalog: Catalog,
        storage: Arc<dyn LibraryStorageService>,
    ) -> Self {
        Self {
            info,
            catalog,
            storage,
        }
    }

    pub async fn open(
        info: LibraryInfo,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> AppResult<Self> {
        let device_id = device_id.into();
        let catalog = Catalog::open(CatalogConfig {
            db_path: info.db_path.clone(),
            device_id: DeviceId(device_id.clone()),
            node_id: NodeId(format!("node:{device_id}")),
            device_name: device_name.into(),
            library_name: info.name.clone(),
        })
        .await
        .map_err(catalog_error)?;
        Ok(Self::new(info, catalog, storage))
    }

    pub async fn create(
        info: LibraryInfo,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> AppResult<Self> {
        let device_id = device_id.into();
        let catalog = Catalog::create(CatalogConfig {
            db_path: info.db_path.clone(),
            device_id: DeviceId(device_id.clone()),
            node_id: NodeId(format!("node:{device_id}")),
            device_name: device_name.into(),
            library_name: info.name.clone(),
        })
        .await
        .map_err(catalog_error)?;
        Ok(Self::new(info, catalog, storage))
    }

    pub(crate) fn artwork_path_for_view(
        &self,
        blob_id: Option<&BlobId>,
        original_path: Option<PathBuf>,
        edge_px: u32,
    ) -> Option<PathBuf> {
        let Some(blob_id) = blob_id else {
            return original_path;
        };

        let mut specs = self.storage.artwork_thumbnail_specs();
        specs.sort_by_key(|spec| spec.edge_px.abs_diff(edge_px));

        specs
            .into_iter()
            .map(|spec| self.storage.artwork_thumbnail_path(blob_id, spec))
            .find(|path| path.exists())
            .or(original_path)
    }

    pub fn prepare_import(&self, path: PathBuf) -> AppResult<ImportPlan> {
        self.prepare_import_with_progress(path, |_| {})
    }

    pub fn prepare_import_with_progress(
        &self,
        path: PathBuf,
        on_progress: impl FnMut(ImportScanProgress),
    ) -> AppResult<ImportPlan> {
        eprintln!("[tape-app] scanning import path {}", path.display());
        let plan = tape_import::scan_path_with_progress(path, on_progress).map_err(import_error)?;
        let artwork_count = plan
            .tracks
            .iter()
            .filter(|track| track.artwork.is_some())
            .count();
        eprintln!(
            "[tape-app] import scan finished root={} scanned={} audio={} candidates={} artworks={} ignored={} failures={}",
            plan.root.display(),
            plan.scanned_files,
            plan.audio_files,
            plan.tracks.len(),
            artwork_count,
            plan.ignored.len(),
            plan.failures.len()
        );
        Ok(plan)
    }

    pub async fn commit_import(&self, plan: ImportPlan) -> AppResult<LibraryImportSummary> {
        let mut summary = LibraryImportSummary::default();
        let mut planned_blob_ids = BTreeSet::new();
        let mut planned_artwork_blob_ids = BTreeSet::new();
        let mut tracks_to_register = Vec::new();
        let mut blobs_to_upsert = Vec::new();
        let mut artworks_to_store = Vec::new();
        let mut cover_art_to_set = Vec::new();

        for candidate in plan.tracks {
            let blob_id = candidate.track.blob_id.clone();
            let track_id = candidate.track.track_id.clone();
            if !planned_blob_ids.insert(blob_id.clone()) {
                eprintln!(
                    "[tape-app] import duplicate blob in plan blob_id={} path={}",
                    blob_id.0,
                    candidate.source_path.display()
                );
                summary.duplicate_paths += 1;
                continue;
            }

            let existing_track = self
                .catalog
                .track(&candidate.track.track_id)
                .await
                .map_err(catalog_error)?;
            let existing_blob = self
                .catalog
                .blob_entry(&blob_id)
                .await
                .map_err(catalog_error)?;

            if let Some(artwork) = candidate.artwork.clone() {
                if planned_artwork_blob_ids.insert(artwork.blob_id.clone()) {
                    artworks_to_store.push(artwork.clone());
                }
                if existing_track
                    .as_ref()
                    .is_none_or(|track| track.cover_art.as_ref() != Some(&artwork.blob_id))
                {
                    cover_art_to_set.push((track_id, artwork.blob_id, artwork.size_bytes));
                }
            }

            if existing_track.is_none() {
                tracks_to_register.push(candidate.track);
                blobs_to_upsert.push(present_blob_entry(&candidate.blob));
            } else {
                self.classify_existing_blob(
                    &candidate.blob,
                    existing_blob,
                    &mut summary,
                    &mut blobs_to_upsert,
                )?;
            }
        }

        summary.ignored_paths = plan.ignored.len();
        summary.failed_paths = plan.failures.len();

        eprintln!(
            "[tape-app] committing import root={} new_tracks={} blob_upserts={}",
            plan.root.display(),
            tracks_to_register.len(),
            blobs_to_upsert.len() + artworks_to_store.len()
        );

        let track_summary = self.register_tracks(tracks_to_register).await?;
        summary.imported_tracks = track_summary.applied as usize;
        if track_summary.duplicates > 0 {
            summary.already_known += track_summary.duplicates as usize;
        }

        let artwork_entries = self.store_artworks(artworks_to_store).await?;
        summary.imported_artworks = artwork_entries.len();
        blobs_to_upsert.extend(artwork_entries);
        self.upsert_blobs(blobs_to_upsert).await?;
        let cover_summary = self.set_cover_art(cover_art_to_set).await?;
        summary.cover_art_updates = cover_summary.applied as usize;

        eprintln!(
            "[tape-app] import commit finished imported={} artworks={} cover_updates={} already_known={} refreshed_paths={} duplicate_paths={} ignored={} failures={}",
            summary.imported_tracks,
            summary.imported_artworks,
            summary.cover_art_updates,
            summary.already_known,
            summary.refreshed_local_paths,
            summary.duplicate_paths,
            summary.ignored_paths,
            summary.failed_paths
        );

        Ok(summary)
    }

    fn classify_existing_blob(
        &self,
        blob: &tape_import::BlobImportCandidate,
        existing_blob: Option<BlobCacheEntry>,
        summary: &mut LibraryImportSummary,
        blobs_to_upsert: &mut Vec<BlobCacheEntry>,
    ) -> AppResult<()> {
        let Some(existing_blob) = existing_blob else {
            blobs_to_upsert.push(present_blob_entry(blob));
            summary.refreshed_local_paths += 1;
            return Ok(());
        };

        if existing_blob.local_path.as_deref() == Some(blob.source_path.as_path()) {
            summary.already_known += 1;
            return Ok(());
        }

        let previous_path_exists = existing_blob
            .local_path
            .as_ref()
            .is_some_and(|previous_path| previous_path.exists());

        if previous_path_exists {
            summary.duplicate_paths += 1;
            return Ok(());
        }

        blobs_to_upsert.push(present_blob_entry(blob));
        summary.refreshed_local_paths += 1;
        Ok(())
    }

    async fn register_tracks(
        &self,
        tracks: Vec<TrackRegistration>,
    ) -> AppResult<tape_catalog::ApplySummary> {
        if tracks.is_empty() {
            return Ok(tape_catalog::ApplySummary::default());
        }

        eprintln!("[tape-app] registering {} imported tracks", tracks.len());
        self.catalog
            .register_tracks(tracks)
            .await
            .map_err(catalog_error)
    }

    async fn upsert_blobs(&self, entries: Vec<BlobCacheEntry>) -> AppResult<()> {
        if entries.is_empty() {
            return Ok(());
        }

        eprintln!("[tape-app] upserting {} imported blobs", entries.len());
        self.catalog
            .upsert_blob_entries(entries)
            .await
            .map_err(catalog_error)
    }

    async fn store_artworks(
        &self,
        artworks: Vec<tape_import::ArtworkImportCandidate>,
    ) -> AppResult<Vec<BlobCacheEntry>> {
        if artworks.is_empty() {
            return Ok(Vec::new());
        }

        eprintln!("[tape-app] storing {} imported artworks", artworks.len());
        self.storage.ensure_roots().await?;
        let mut entries = Vec::new();

        for artwork in artworks {
            let blob = tape_import::read_artwork(&artwork).map_err(import_error)?;
            let path = self
                .storage
                .artwork_original_path(&blob.blob_id, blob.file_extension.as_deref());
            write_file_if_missing(&path, &blob.bytes).await?;
            self.write_artwork_thumbnails(&blob.blob_id, &blob.bytes)
                .await?;

            entries.push(BlobCacheEntry {
                blob_id: blob.blob_id,
                status: BlobCacheStatus::Present,
                local_path: Some(path),
                size_bytes: Some(blob.size_bytes),
            });
        }

        Ok(entries)
    }

    async fn write_artwork_thumbnails(&self, blob_id: &BlobId, bytes: &[u8]) -> AppResult<()> {
        let specs = self.storage.artwork_thumbnail_specs();
        if specs.is_empty() {
            return Ok(());
        }

        let image = match image::load_from_memory(bytes) {
            Ok(image) => image,
            Err(error) => {
                eprintln!(
                    "[tape-app] skipping artwork thumbnails for blob_id={blob_id:?}: {error}"
                );
                return Ok(());
            }
        };
        for spec in specs {
            let path = self.storage.artwork_thumbnail_path(blob_id, spec);
            if path.exists() {
                continue;
            }
            create_parent_dir(&path).await?;
            let thumbnail = image.thumbnail(spec.edge_px, spec.edge_px);
            thumbnail
                .save_with_format(&path, image_format(spec.format))
                .map_err(|error| {
                    AppError::new(format!(
                        "failed to write artwork thumbnail {}: {error}",
                        path.display()
                    ))
                })?;
        }
        Ok(())
    }

    async fn set_cover_art(
        &self,
        entries: Vec<(TrackId, BlobId, u64)>,
    ) -> AppResult<tape_catalog::ApplySummary> {
        if entries.is_empty() {
            return Ok(tape_catalog::ApplySummary::default());
        }

        eprintln!(
            "[tape-app] setting cover art for {} imported tracks",
            entries.len()
        );
        self.catalog
            .set_cover_arts(entries)
            .await
            .map_err(catalog_error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryImportSummary {
    pub imported_tracks: usize,
    pub imported_artworks: usize,
    pub cover_art_updates: usize,
    pub already_known: usize,
    pub refreshed_local_paths: usize,
    pub duplicate_paths: usize,
    pub ignored_paths: usize,
    pub failed_paths: usize,
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error:?}"))
}

fn import_error(error: tape_import::ImportError) -> AppError {
    AppError::new(format!("import error: {error}"))
}

fn present_blob_entry(blob: &tape_import::BlobImportCandidate) -> BlobCacheEntry {
    BlobCacheEntry {
        blob_id: blob.blob_id.clone(),
        status: BlobCacheStatus::Present,
        local_path: Some(blob.source_path.clone()),
        size_bytes: Some(blob.size_bytes),
    }
}

async fn write_file_if_missing(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if path.exists() {
        return Ok(());
    }
    create_parent_dir(path).await?;
    tokio::fs::write(path, bytes).await.map_err(|error| {
        AppError::new(format!("failed to write file {}: {error}", path.display()))
    })?;
    Ok(())
}

async fn create_parent_dir(path: &Path) -> AppResult<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    tokio::fs::create_dir_all(parent).await.map_err(|error| {
        AppError::new(format!(
            "failed to create directory {}: {error}",
            parent.display()
        ))
    })
}

fn image_format(format: ArtworkImageFormat) -> image::ImageFormat {
    match format {
        ArtworkImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ArtworkImageFormat::Png => image::ImageFormat::Png,
        ArtworkImageFormat::Webp => image::ImageFormat::WebP,
    }
}
