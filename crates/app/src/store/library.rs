use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::SystemTime;

use std::collections::HashMap;

use tape_catalog::{Catalog, CatalogConfig};
use tape_core::ops::{self, DeviceId, DeviceKey};
use tape_core::{BlobId, LibraryId};
use tape_storage::{Status, Storage, StoredFile};

use crate::store::library_storage::{
    ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageService,
};
use crate::{AppError, AppResult};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryInfo {
    /// Local: this device's record of the library.
    pub id: u64,
    /// The library's id on every device that has it.
    pub library_id: LibraryId,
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
    thumbnails: Arc<Mutex<ThumbnailCache>>,
}

// Downloads can write thumbnails without an open library. Keep weak
// references so they can invalidate that blob wherever it is cached.
static THUMBNAIL_CACHES: Mutex<Vec<Weak<Mutex<ThumbnailCache>>>> = Mutex::new(Vec::new());

#[derive(Default)]
struct ThumbnailCache {
    specs: HashMap<u32, Vec<ArtworkThumbnailSpec>>,
    paths: HashMap<BlobId, HashMap<u32, Option<PathBuf>>>,
}

pub(crate) fn invalidate_thumbnail(blob: BlobId) {
    let mut caches = THUMBNAIL_CACHES.lock().unwrap_or_else(|e| e.into_inner());
    caches.retain(|cache| {
        let Some(cache) = cache.upgrade() else {
            return false;
        };
        cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .paths
            .remove(&blob);
        true
    });
}

/// One lookup guard for a batch of rows and a target thumbnail size.
pub(crate) struct ArtworkLookup<'a> {
    storage: &'a dyn LibraryStorageService,
    edge_px: u32,
    cache: MutexGuard<'a, ThumbnailCache>,
}

impl ArtworkLookup<'_> {
    pub(crate) fn path(
        &mut self,
        blob: Option<&BlobId>,
        original: Option<PathBuf>,
    ) -> Option<PathBuf> {
        let Some(blob) = blob else {
            return original;
        };
        let ThumbnailCache { paths, specs, .. } = &mut *self.cache;
        paths
            .entry(*blob)
            .or_default()
            .entry(self.edge_px)
            .or_insert_with(|| {
                specs[&self.edge_px]
                    .iter()
                    .map(|&spec| self.storage.artwork_thumbnail_path(blob, spec))
                    .find(|path| path.exists())
            })
            .clone()
            .or(original)
    }
}

impl Library {
    pub(crate) fn new(
        info: LibraryInfo,
        catalog: Catalog,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> Self {
        let thumbnails = Arc::default();
        {
            let mut caches = THUMBNAIL_CACHES.lock().unwrap_or_else(|e| e.into_inner());
            caches.retain(|cache| cache.strong_count() > 0);
            caches.push(Arc::downgrade(&thumbnails));
        }
        Self {
            files,
            info,
            catalog,
            storage,
            thumbnails,
        }
    }

    /// Open a library this device has. Its device id is the one it was
    /// created with.
    pub async fn open(
        info: LibraryInfo,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> AppResult<Self> {
        let catalog = Catalog::open(info.db_path.clone()).await?;
        Ok(Self::new(info, catalog, storage, files))
    }

    pub async fn create(
        info: LibraryInfo,
        device_id: DeviceId,
        device_key: DeviceKey,
        device_name: impl Into<String>,
        secret: ops::DiscoverySecret,
        storage: Arc<dyn LibraryStorageService>,
        files: Storage,
    ) -> AppResult<Self> {
        let catalog = Catalog::create_with_secret(
            CatalogConfig {
                db_path: info.db_path.clone(),
                device_id,
                device_key,
                device_name: device_name.into(),
                library_id: info.library_id.0.clone(),
                library_name: info.name.clone(),
            },
            secret,
        )
        .await?;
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

    /// What this device has of these files, as its storage records it (one
    /// query, no look at the disk: a file gone from it is found by
    /// `files::watch` where the app's files are watched, else by
    /// `Storage::locate` when it is opened). The blobs are read before the
    /// future starts, so that it holds no borrow of them.
    pub(crate) fn local_files<'a>(
        &self,
        blobs: impl IntoIterator<Item = &'a BlobId>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<LocalFiles>> + Send>> {
        let blobs: Vec<ops::BlobId> = blobs.into_iter().copied().collect();
        let files = self.files.clone();
        Box::pin(async move { Ok(LocalFiles(files.get_many(&blobs).await?)) })
    }

    pub(crate) fn artwork_path_for_view(
        &self,
        blob_id: Option<&BlobId>,
        original_path: Option<PathBuf>,
        edge_px: u32,
    ) -> Option<PathBuf> {
        self.artwork_lookup(edge_px).path(blob_id, original_path)
    }

    pub(crate) fn artwork_lookup(&self, edge_px: u32) -> ArtworkLookup<'_> {
        let mut cache = self.thumbnails.lock().unwrap_or_else(|e| e.into_inner());
        cache.specs.entry(edge_px).or_insert_with(|| {
            let mut specs = self.storage.artwork_thumbnail_specs();
            specs.sort_by_key(|spec| spec.edge_px.abs_diff(edge_px));
            specs
        });
        ArtworkLookup {
            storage: &*self.storage,
            edge_px,
            cache,
        }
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
    let blob_id = *blob_id;
    tokio::task::spawn_blocking(move || {
        let image = match image::load_from_memory(&bytes) {
            Ok(image) => image,
            Err(error) => {
                log::warn!("skipping artwork thumbnails for blob_id={blob_id:?}: {error}");
                return Ok(());
            }
        };
        for (path, spec) in missing {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    AppError::Failed(format!("failed to create {}: {error}", parent.display()))
                })?;
            }
            let failed = |error: &dyn std::fmt::Display| {
                AppError::Failed(format!(
                    "failed to write artwork thumbnail {}: {error}",
                    path.display()
                ))
            };
            // Encoded in memory, so that a write error (a full disk) is
            // seen, not lost in a buffer dropped without its flush.
            let mut encoded = std::io::Cursor::new(Vec::new());
            image
                .thumbnail(spec.edge_px, spec.edge_px)
                .write_to(&mut encoded, image_format(spec.format))
                .map_err(|error| failed(&error))?;
            // Written aside, then renamed: views look for thumbnails while
            // they are written, and must not find one half done.
            let partial = partial_thumbnail_path(&path);
            std::fs::write(&partial, encoded.into_inner())
                .and_then(|()| std::fs::rename(&partial, &path))
                .map_err(|error| {
                    let _ = std::fs::remove_file(&partial);
                    failed(&error)
                })?;
            invalidate_thumbnail(blob_id);
        }
        Ok(())
    })
    .await
    .map_err(|error| AppError::Failed(format!("artwork thumbnails: {error}")))?
}

/// What this device has of some files, as the device storage says, for
/// views: read once per page, not per row.
#[derive(Debug, Default)]
pub(crate) struct LocalFiles(HashMap<ops::BlobId, StoredFile>);

impl LocalFiles {
    fn row(&self, blob: &BlobId) -> Option<&StoredFile> {
        self.0.get(blob)
    }

    /// Whether the file is not here, nor on its way: no row (never here) or
    /// gone. Only then do views say who else has it.
    pub(crate) fn may_be_elsewhere(&self, blob: &BlobId) -> bool {
        self.row(blob)
            .is_none_or(|file| file.status == Status::Missing)
    }

    /// Where the file is, if its row says it is here.
    pub(crate) fn path(&self, blob: Option<&BlobId>) -> Option<PathBuf> {
        self.row(blob?)
            .filter(|file| file.status == Status::Present)
            .map(|file| file.path.clone())
    }

    /// A track's audio file: here, being downloaded, queued for download,
    /// failed to download in this session, gone (it was here), or not here.
    pub(crate) fn file_status(
        &self,
        blob: Option<&BlobId>,
        marks: &crate::files::downloads::DownloadMarks,
    ) -> crate::FileStatus {
        use crate::FileStatus;
        let Some(blob) = blob else {
            return FileStatus::Remote;
        };
        if let Some(path) = self.path(Some(blob)) {
            return FileStatus::Local(path);
        }
        let status = self.row(blob).map(|file| file.status);
        if marks.pending.contains(blob) {
            return FileStatus::Pending;
        }
        if status == Some(Status::Downloading) {
            return FileStatus::Downloading;
        }
        if let Some(reason) = marks.failures.get(blob) {
            return FileStatus::Failed(reason.clone());
        }
        match status {
            Some(Status::Present | Status::Missing) => FileStatus::Missing,
            Some(Status::Downloading) | None => FileStatus::Remote,
        }
    }
}

/// Where a thumbnail is written before it is renamed to `path`. One left by
/// a stopped app is written over by the next attempt, and deleted with the
/// cover's thumbnails.
pub(crate) fn partial_thumbnail_path(path: &std::path::Path) -> PathBuf {
    let mut partial = path.to_path_buf().into_os_string();
    partial.push(".part");
    PathBuf::from(partial)
}

fn image_format(format: ArtworkImageFormat) -> image::ImageFormat {
    match format {
        ArtworkImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ArtworkImageFormat::Png => image::ImageFormat::Png,
        ArtworkImageFormat::Webp => image::ImageFormat::WebP,
    }
}
