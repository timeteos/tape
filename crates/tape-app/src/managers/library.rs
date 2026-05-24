use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::SystemTime;

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, Catalog, CatalogConfig};
use tape_core::{DeviceId, NodeId, TrackRegistration};
use tape_import::{ImportPlan, ImportScanProgress};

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
}

impl Library {
    pub(crate) fn new(info: LibraryInfo, catalog: Catalog) -> Self {
        Self { info, catalog }
    }

    pub async fn open(
        info: LibraryInfo,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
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
        Ok(Self::new(info, catalog))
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
        eprintln!(
            "[tape-app] import scan finished root={} scanned={} audio={} candidates={} ignored={} failures={}",
            plan.root.display(),
            plan.scanned_files,
            plan.audio_files,
            plan.tracks.len(),
            plan.ignored.len(),
            plan.failures.len()
        );
        Ok(plan)
    }

    pub async fn commit_import(&self, plan: ImportPlan) -> AppResult<LibraryImportSummary> {
        let mut summary = LibraryImportSummary::default();
        let mut planned_blob_ids = BTreeSet::new();
        let mut tracks_to_register = Vec::new();
        let mut blobs_to_upsert = Vec::new();

        for candidate in plan.tracks {
            let blob_id = candidate.track.blob_id.clone();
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
            blobs_to_upsert.len()
        );

        let track_summary = self.register_tracks(tracks_to_register).await?;
        summary.imported_tracks = track_summary.applied as usize;
        if track_summary.duplicates > 0 {
            summary.already_known += track_summary.duplicates as usize;
        }

        self.upsert_blobs(blobs_to_upsert).await?;

        eprintln!(
            "[tape-app] import commit finished imported={} already_known={} refreshed_paths={} duplicate_paths={} ignored={} failures={}",
            summary.imported_tracks,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryImportSummary {
    pub imported_tracks: usize,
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
