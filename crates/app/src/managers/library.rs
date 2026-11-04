use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use std::collections::HashMap;

use tape_catalog::{Catalog, CatalogConfig};
use tape_core::ops::{self, DeviceId, DeviceKey, NewTrack};
use tape_core::{BlobId, TrackId};
use tape_import::{ImportPlan, ImportScanProgress};
use tape_storage::{Origin, Status, Storage, StoredFile};

use crate::library_storage::{ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageService};
use crate::{AppError, AppResult};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryInfo {
    /// Local: this device's record of the library.
    pub id: u64,
    /// The library's id on every device that has it.
    pub library_id: String,
    pub name: String,
    pub created_at: SystemTime,
    pub db_path: PathBuf,
    pub last_synced: Option<SystemTime>,
}

#[derive(Clone)]
pub struct Library {
    pub info: LibraryInfo,
    pub(crate) catalog: Catalog,
    /// Where the app's own files go (paths by blob).
    pub(crate) storage: Arc<dyn LibraryStorageService>,
    /// Which files this device has, for all its libraries (ADR 0003).
    pub(crate) files: Storage,
}

impl Library {
    pub(crate) fn new(
        info: LibraryInfo,
        catalog: Catalog,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> Self {
        Self {
            files,
            info,
            catalog,
            storage,
        }
    }

    /// Open a library this device has. Its device id is the one it was
    /// created with.
    pub async fn open(
        info: LibraryInfo,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> AppResult<Self> {
        let catalog = Catalog::open(info.db_path.clone())
            .await
            .map_err(catalog_error)?;
        Ok(Self::new(info, catalog, storage, files))
    }

    pub async fn create(
        info: LibraryInfo,
        device_id: DeviceId,
        device_key: DeviceKey,
        device_name: impl Into<String>,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> AppResult<Self> {
        let catalog = Catalog::create(catalog_config(
            &info,
            device_id,
            device_key,
            device_name.into(),
        ))
        .await
        .map_err(catalog_error)?;
        Ok(Self::new(info, catalog, storage, files))
    }

    pub fn device_id(&self) -> DeviceId {
        self.catalog.device_id()
    }

    /// This library's log, as the replication protocol reads and appends
    /// it.
    pub fn replication_log(&self) -> crate::CatalogLog {
        crate::CatalogLog::new(self.catalog.clone())
    }

    /// What this device has of these files (one query). The blobs are read
    /// before the future starts, so that it holds no borrow of them.
    pub(crate) fn local_files<'a>(
        &self,
        blobs: impl IntoIterator<Item = &'a BlobId>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<LocalFiles>> + Send>> {
        let blobs: Vec<ops::BlobId> = blobs
            .into_iter()
            .filter_map(|blob| ops::BlobId::try_from(blob).ok())
            .collect();
        let files = self.files.clone();
        Box::pin(async move {
            let mut rows = files.get_many(&blobs).await.map_err(storage_error)?;
            // A present file gone from the disk is recorded missing at once:
            // it may be shown as a problem, and comes back only once hashed
            // (`Storage::locate`), not merely because a file is there again.
            for file in rows.values_mut() {
                if file.status == Status::Present
                    && !file.path.exists()
                    && files
                        .change_status(file, Status::Missing)
                        .await
                        .map_err(storage_error)?
                {
                    file.status = Status::Missing;
                }
            }
            Ok(LocalFiles(rows))
        })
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
        // Aligned with `tracks_to_register`.
        let mut artwork_of_new_tracks = Vec::new();
        let mut files_to_record = Vec::new();
        let mut artworks_to_store = Vec::new();

        // One row per blob on the device: a file it already has, wherever,
        // stays where it is (ADR 0005, section 3).
        let blobs: Vec<ops::BlobId> = plan
            .tracks
            .iter()
            .filter_map(|candidate| ops::BlobId::try_from(&candidate.blob.blob_id).ok())
            .collect();
        let known = self.files.get_many(&blobs).await.map_err(storage_error)?;

        for candidate in plan.tracks {
            let blob_id = candidate.blob.blob_id.clone();
            if !planned_blob_ids.insert(blob_id.clone()) {
                eprintln!(
                    "[tape-app] import duplicate blob in plan blob_id={} path={}",
                    blob_id.0,
                    candidate.source_path.display()
                );
                summary.duplicate_paths += 1;
                continue;
            }
            let here = present_here(&known, &blob_id);

            // A file already in the library is not imported again; only
            // where this device finds it is refreshed.
            let existing_tracks = self
                .catalog
                .tracks_with_blob(&blob_id)
                .await
                .map_err(catalog_error)?;
            if !existing_tracks.is_empty() {
                match here {
                    Some(path) if path == candidate.blob.source_path => summary.already_known += 1,
                    Some(_) => summary.duplicate_paths += 1,
                    None => {
                        files_to_record.push(user_file(&candidate.blob)?);
                        summary.refreshed_local_paths += 1;
                    }
                }
                continue;
            }

            if let Some(artwork) = &candidate.artwork
                && planned_artwork_blob_ids.insert(artwork.blob_id.clone())
            {
                artworks_to_store.push(artwork.clone());
            }
            artwork_of_new_tracks.push(candidate.artwork);
            tracks_to_register.push(candidate.track);
            if here.is_none() {
                files_to_record.push(user_file(&candidate.blob)?);
            }
        }

        summary.ignored_paths = plan.ignored.len();
        summary.failed_paths = plan.failures.len();

        eprintln!(
            "[tape-app] committing import root={} new_tracks={} blob_upserts={}",
            plan.root.display(),
            tracks_to_register.len(),
            files_to_record.len() + artworks_to_store.len()
        );

        let new_track_ids = self.register_tracks(tracks_to_register).await?;
        summary.imported_tracks = new_track_ids.len();

        // Covers are recorded as they are written.
        let artwork_files = self.store_artworks(artworks_to_store).await?;
        summary.imported_artworks = artwork_files.len();
        self.record_files(files_to_record).await?;

        let covers: Vec<_> = new_track_ids
            .into_iter()
            .zip(artwork_of_new_tracks)
            .filter_map(|(track, artwork)| {
                artwork.map(|artwork| (track, artwork.blob_id, artwork.size_bytes))
            })
            .collect();
        summary.cover_art_updates = covers.len();
        self.set_cover_art(covers).await?;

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

    async fn register_tracks(&self, tracks: Vec<NewTrack>) -> AppResult<Vec<TrackId>> {
        if tracks.is_empty() {
            return Ok(Vec::new());
        }

        eprintln!("[tape-app] registering {} imported tracks", tracks.len());
        self.catalog
            .register_tracks(tracks)
            .await
            .map_err(catalog_error)
    }

    async fn record_files(&self, files: Vec<StoredFile>) -> AppResult<()> {
        if files.is_empty() {
            return Ok(());
        }
        eprintln!("[tape-app] recording {} imported files", files.len());
        self.files.record(&files).await.map_err(storage_error)
    }

    async fn store_artworks(
        &self,
        artworks: Vec<tape_import::ArtworkImportCandidate>,
    ) -> AppResult<Vec<StoredFile>> {
        if artworks.is_empty() {
            return Ok(Vec::new());
        }

        eprintln!("[tape-app] storing {} imported artworks", artworks.len());
        self.storage.ensure_roots().await?;
        let mut entries = Vec::new();

        for artwork in artworks {
            let blob = tape_import::read_artwork(&artwork).map_err(import_error)?;
            let id = ops_blob(&blob.blob_id)?;
            // One row per blob: a cover the device has already (another
            // track's, or one being downloaded) stays as it is, and one
            // reported missing stays missing (`claim` below refuses it).
            if self
                .files
                .locate(id)
                .await
                .map_err(storage_error)?
                .is_some()
            {
                continue;
            }
            let path = self
                .storage
                .artwork_original_path(&blob.blob_id, blob.file_extension.as_deref());
            // Written aside under a name of its own; its row is reserved
            // (`downloading`: not to be read), then the file moved into
            // place, then the row published. Never over a file being
            // downloaded there, never shown before it is whole.
            let aside = path.with_extension(format!("{:016x}.import", rand::random::<u64>()));
            write_file(&aside, &blob.bytes).await?;
            let mut file = StoredFile {
                blob: id,
                path: path.clone(),
                status: Status::Downloading,
                origin: Origin::App,
                size: blob.size_bytes,
            };
            if !self.files.claim(&file).await.map_err(storage_error)? {
                let _ = tokio::fs::remove_file(&aside).await;
                continue;
            }
            if let Err(error) = tokio::fs::rename(&aside, &path).await {
                let _ = tokio::fs::remove_file(&aside).await;
                let _ = self.files.abandon_download(id).await;
                return Err(AppError::new(format!(
                    "failed to write file {}: {error}",
                    path.display()
                )));
            }
            if !self
                .files
                .finish_download(id, &path)
                .await
                .map_err(storage_error)?
            {
                continue;
            }
            file.status = Status::Present;
            self.write_artwork_thumbnails(&blob.blob_id, &blob.bytes)
                .await?;
            entries.push(file);
        }

        Ok(entries)
    }

    /// Decoding and resizing run on a blocking thread: they would hold up
    /// the async runtime.
    pub(crate) async fn write_artwork_thumbnails(
        &self,
        blob_id: &BlobId,
        bytes: &[u8],
    ) -> AppResult<()> {
        write_artwork_thumbnails(&*self.storage, blob_id, bytes).await
    }

    async fn set_cover_art(&self, entries: Vec<(TrackId, BlobId, u64)>) -> AppResult<()> {
        if entries.is_empty() {
            return Ok(());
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

fn catalog_config(
    info: &LibraryInfo,
    device_id: DeviceId,
    device_key: DeviceKey,
    device_name: String,
) -> CatalogConfig {
    CatalogConfig {
        db_path: info.db_path.clone(),
        device_id,
        device_key,
        device_name,
        library_id: info.library_id.clone(),
        library_name: info.name.clone(),
    }
}

/// Thumbnails of a cover, those not made yet. Decoding and resizing run on
/// a blocking thread: they would hold up the async runtime.
pub(crate) async fn write_artwork_thumbnails(
    storage: &dyn LibraryStorageService,
    blob_id: &BlobId,
    bytes: &[u8],
) -> AppResult<()> {
    let missing: Vec<(PathBuf, ArtworkThumbnailSpec)> = storage
        .artwork_thumbnail_specs()
        .into_iter()
        .map(|spec| (storage.artwork_thumbnail_path(blob_id, spec), spec))
        .filter(|(path, _)| !path.exists())
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let bytes = bytes.to_vec();
    let blob_id = blob_id.clone();
    tokio::task::spawn_blocking(move || {
        let image = match image::load_from_memory(&bytes) {
            Ok(image) => image,
            Err(error) => {
                eprintln!(
                    "[tape-app] skipping artwork thumbnails for blob_id={blob_id:?}: {error}"
                );
                return Ok(());
            }
        };
        for (path, spec) in missing {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    AppError::new(format!("failed to create {}: {error}", parent.display()))
                })?;
            }
            image
                .thumbnail(spec.edge_px, spec.edge_px)
                .save_with_format(&path, image_format(spec.format))
                .map_err(|error| {
                    AppError::new(format!(
                        "failed to write artwork thumbnail {}: {error}",
                        path.display()
                    ))
                })?;
        }
        Ok(())
    })
    .await
    .map_err(|error| AppError::new(format!("artwork thumbnails: {error}")))?
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error:?}"))
}

fn import_error(error: tape_import::ImportError) -> AppError {
    AppError::new(format!("import error: {error}"))
}

/// What this device has of some files, as the device storage says, for
/// views: read once per page, not per row.
#[derive(Debug, Default)]
pub(crate) struct LocalFiles(HashMap<ops::BlobId, StoredFile>);

impl LocalFiles {
    fn row(&self, blob: &BlobId) -> Option<&StoredFile> {
        self.0.get(&ops::BlobId::try_from(blob).ok()?)
    }

    /// Where the file is, if it is here: present, and on the disk.
    pub(crate) fn path(&self, blob: Option<&BlobId>) -> Option<PathBuf> {
        self.row(blob?)
            .filter(|file| file.status == Status::Present && file.path.exists())
            .map(|file| file.path.clone())
    }

    /// A track's audio file: here, not here, or gone (it was here).
    pub(crate) fn availability(&self, blob: Option<&BlobId>) -> crate::TrackAvailability {
        use crate::TrackAvailability;
        let Some(blob) = blob else {
            return TrackAvailability::Remote;
        };
        if let Some(path) = self.path(Some(blob)) {
            return TrackAvailability::Local(path);
        }
        match self.row(blob).map(|file| file.status) {
            Some(Status::Present | Status::Missing) => TrackAvailability::Missing,
            Some(Status::Downloading) | None => TrackAvailability::Remote,
        }
    }
}

pub(crate) fn storage_error(error: tape_storage::StorageError) -> AppError {
    AppError::new(error.to_string())
}

pub(crate) fn ops_blob(blob: &BlobId) -> AppResult<ops::BlobId> {
    ops::BlobId::try_from(blob).map_err(|_| AppError::new(format!("not a blob id: {}", blob.0)))
}

/// An imported file: the user's, where it is.
fn user_file(blob: &tape_import::BlobImportCandidate) -> AppResult<StoredFile> {
    Ok(StoredFile {
        blob: ops_blob(&blob.blob_id)?,
        path: blob.source_path.clone(),
        status: Status::Present,
        origin: Origin::User,
        size: blob.size_bytes,
    })
}

/// Where this device has `blob`, if its row says present and the file is
/// there.
fn present_here<'a>(
    known: &'a HashMap<ops::BlobId, StoredFile>,
    blob: &BlobId,
) -> Option<&'a Path> {
    let blob = ops::BlobId::try_from(blob).ok()?;
    known
        .get(&blob)
        .filter(|file| file.status == Status::Present && file.path.exists())
        .map(|file| file.path.as_path())
}

async fn write_file(path: &Path, bytes: &[u8]) -> AppResult<()> {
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
