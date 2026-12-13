use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::SystemTime;

use std::collections::HashMap;

use tape_catalog::{Catalog, CatalogConfig};
use tape_core::ops::{self, DeviceId, DeviceKey};
use tape_core::{BlobId, LibraryId};
use tape_storage::{ImageSize, Status, Storage, StoredFile};

use crate::store::library_storage::{
    ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageService,
};
use crate::{AppError, AppResult, Artwork};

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

/// The thumbnails that exist, by blob.
#[derive(Default)]
struct ThumbnailCache {
    paths: HashMap<BlobId, Vec<(u32, PathBuf)>>,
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

/// One lookup guard for a batch of rows.
pub(crate) struct ArtworkLookup<'a> {
    storage: &'a dyn LibraryStorageService,
    /// The thumbnail sizes, smallest first.
    specs: Vec<ArtworkThumbnailSpec>,
    cache: MutexGuard<'a, ThumbnailCache>,
    /// Per-batch deduplication so tracks sharing an album cover only check
    /// the filesystem once.
    resolved: HashMap<BlobId, Option<Artwork>>,
}

impl ArtworkLookup<'_> {
    /// The files of a cover: its thumbnails that exist, and its original
    /// when it is on this device. `None` when there is neither, or when the
    /// device does not know the cover's size (the row's, whatever its status:
    /// a missing original can still have thumbnails).
    ///
    /// A view is never given a file that is not on the disk. The original's
    /// row may say present for a file deleted while the app was closed, until
    /// the check at startup marks it missing, so it is looked for on the disk
    /// too: a view given a missing file may not retry it once it is back.
    pub(crate) fn get(&mut self, blob: Option<&BlobId>, local: &LocalFiles) -> Option<Artwork> {
        let blob = blob?;
        if let Some(cached) = self.resolved.get(blob) {
            return cached.clone();
        }
        let result = local.image(blob).and_then(|size| {
            let short_edge = size.width.min(size.height);
            let thumbnails = self
                .cache
                .paths
                .entry(*blob)
                .or_insert_with(|| {
                    self.specs
                        .iter()
                        .filter(|spec| spec.edge_px < short_edge)
                        .map(|&spec| {
                            (
                                spec.edge_px,
                                self.storage.artwork_thumbnail_path(blob, spec),
                            )
                        })
                        .filter(|(_, path)| path.exists())
                        .collect()
                })
                .clone();
            let original = local.path(Some(blob)).filter(|path| path.exists());
            (!thumbnails.is_empty() || original.is_some()).then_some(Artwork {
                thumbnails,
                original,
                size,
            })
        });
        self.resolved.insert(*blob, result.clone());
        result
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
    /// `Storage::locate` when it is opened; `ArtworkLookup::get` checks the
    /// disk for the covers it hands to a view). The blobs are read before the
    /// future starts, so that it holds no borrow of them.
    pub(crate) fn local_files<'a>(
        &self,
        blobs: impl IntoIterator<Item = &'a BlobId>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<LocalFiles>> + Send>> {
        let blobs: Vec<ops::BlobId> = blobs.into_iter().copied().collect();
        let files = self.files.clone();
        Box::pin(async move { Ok(LocalFiles(files.get_many(&blobs).await?)) })
    }

    pub(crate) fn artwork_lookup(&self) -> ArtworkLookup<'_> {
        let mut specs = self.storage.artwork_thumbnail_specs();
        specs.sort_by_key(|spec| spec.edge_px);
        ArtworkLookup {
            storage: &*self.storage,
            specs,
            cache: self.thumbnails.lock().unwrap_or_else(|e| e.into_inner()),
            resolved: HashMap::new(),
        }
    }
}

/// Maximum width or height accepted for thumbnail generation.
const MAX_THUMBNAIL_SOURCE_DIMENSION: u32 = 16_384;
/// Maximum decoded pixel count for a single cover (16 MP = 64 MiB RGBA).
/// Larger covers keep their verified original without generating thumbnails.
const MAX_THUMBNAIL_SOURCE_PIXELS: u64 = 16_000_000;
/// Maximum aggregate decoded RGBA memory across all concurrent thumbnail workers.
const MAX_DECODE_MEMORY_BYTES: u64 = 64 * 1024 * 1024;
/// Per-decode allocator cap passed to `image::Limits` as defense-in-depth.
const MAX_DECODE_ALLOC_BYTES: u64 = 96 * 1024 * 1024;

struct DecodeBudget {
    used: Mutex<u64>,
    freed: Condvar,
}

static DECODE_BUDGET: DecodeBudget = DecodeBudget {
    used: Mutex::new(0),
    freed: Condvar::new(),
};

struct DecodeBudgetGuard {
    bytes: u64,
}

impl Drop for DecodeBudgetGuard {
    fn drop(&mut self) {
        let mut used = DECODE_BUDGET.used.lock().unwrap_or_else(|e| e.into_inner());
        *used = used.saturating_sub(self.bytes);
        DECODE_BUDGET.freed.notify_all();
    }
}

impl DecodeBudget {
    fn acquire(&self, bytes: u64) -> DecodeBudgetGuard {
        let bytes = bytes.clamp(1, MAX_DECODE_MEMORY_BYTES);
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        while *used + bytes > MAX_DECODE_MEMORY_BYTES {
            used = self.freed.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += bytes;
        DecodeBudgetGuard { bytes }
    }
}

/// Counting gate on thumbnail generation: at most half of the machine's cores
/// (one at least) decode and resize covers at once, so that the window and the
/// rest of the app keep the others while a library's covers arrive.
struct ThumbnailWorkers {
    running: Mutex<usize>,
    freed: Condvar,
}

static THUMBNAIL_WORKERS: ThumbnailWorkers = ThumbnailWorkers {
    running: Mutex::new(0),
    freed: Condvar::new(),
};

struct ThumbnailWorkerGuard;

impl Drop for ThumbnailWorkerGuard {
    fn drop(&mut self) {
        let mut running = THUMBNAIL_WORKERS
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *running -= 1;
        THUMBNAIL_WORKERS.freed.notify_one();
    }
}

impl ThumbnailWorkers {
    fn acquire(&self) -> ThumbnailWorkerGuard {
        static PERMITS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let permits = *PERMITS.get_or_init(|| {
            std::thread::available_parallelism().map_or(1, |cores| (cores.get() / 2).max(1))
        });
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        while *running >= permits {
            running = self.freed.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
        ThumbnailWorkerGuard
    }
}

fn decode_budget_bytes(width: u32, height: u32) -> Option<u64> {
    if width == 0
        || height == 0
        || width > MAX_THUMBNAIL_SOURCE_DIMENSION
        || height > MAX_THUMBNAIL_SOURCE_DIMENSION
    {
        return None;
    }
    let pixels = u64::from(width).checked_mul(u64::from(height))?;
    if pixels > MAX_THUMBNAIL_SOURCE_PIXELS {
        return None;
    }
    let bytes = pixels.checked_mul(4)?;
    (bytes <= MAX_DECODE_MEMORY_BYTES).then_some(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThumbnailMode {
    Publish,
    Stage,
}

/// The pixel size of an image, from its header only (no decoding). `None`
/// when the header cannot be read or a side is zero.
pub(crate) fn image_size(bytes: &[u8]) -> Option<ImageSize> {
    dimensions(image::ImageReader::new(std::io::Cursor::new(bytes)))
}

/// [`image_size`] of the file at `path`.
pub(crate) fn image_size_of(path: &std::path::Path) -> Option<ImageSize> {
    dimensions(image::ImageReader::open(path).ok()?)
}

fn dimensions<R: std::io::BufRead + std::io::Seek>(
    reader: image::ImageReader<R>,
) -> Option<ImageSize> {
    let (width, height) = reader.with_guessed_format().ok()?.into_dimensions().ok()?;
    (width > 0 && height > 0).then_some(ImageSize { width, height })
}

/// Thumbnails of a cover, those not made yet. Decoding and resizing run on
/// a blocking thread: they would hold up the async runtime.
pub(crate) async fn write_artwork_thumbnails(
    storage: &dyn LibraryStorageService,
    blob_id: &BlobId,
    bytes: &[u8],
) -> AppResult<()> {
    let bytes = bytes.to_vec();
    let blob_id = *blob_id;
    let specs = storage
        .artwork_thumbnail_specs()
        .into_iter()
        .map(|spec| (storage.artwork_thumbnail_path(&blob_id, spec), spec))
        .collect();
    tokio::task::spawn_blocking(move || {
        write_thumbnails(blob_id, &bytes, specs, ThumbnailMode::Publish).map(|_| ())
    })
    .await
    .map_err(|error| AppError::Failed(format!("artwork thumbnails: {error}")))?
}

/// Generate missing thumbnails into `.part` staging paths without publishing
/// them or invalidating the lookup cache. Returns `(staged, final)` pairs for
/// settlement to either publish or discard.
pub(crate) fn stage_artwork_thumbnails_blocking(
    storage: &dyn LibraryStorageService,
    blob_id: &BlobId,
    bytes: &[u8],
) -> AppResult<Vec<(PathBuf, PathBuf)>> {
    let specs = storage
        .artwork_thumbnail_specs()
        .into_iter()
        .map(|spec| (storage.artwork_thumbnail_path(blob_id, spec), spec))
        .collect();
    write_thumbnails(*blob_id, bytes, specs, ThumbnailMode::Stage)
}

/// Atomically publish staged thumbnails once the download is accepted.
pub(crate) fn publish_staged_artwork_thumbnails_blocking(
    blob_id: BlobId,
    staged: &[(PathBuf, PathBuf)],
) {
    let mut published = false;
    for (partial, final_path) in staged {
        if !partial.exists() {
            continue;
        }
        if final_path.exists() {
            let _ = std::fs::remove_file(partial);
            published = true;
            continue;
        }
        match std::fs::rename(partial, final_path) {
            Ok(()) => published = true,
            Err(error) => {
                let _ = std::fs::remove_file(partial);
                log::warn!(
                    "failed to publish artwork thumbnail {}: {error}",
                    final_path.display()
                );
            }
        }
    }
    if published {
        invalidate_thumbnail(blob_id);
    }
}

/// Remove staged thumbnails for a download that was cancelled or superseded.
pub(crate) fn discard_staged_artwork_thumbnails_blocking(staged: &[(PathBuf, PathBuf)]) {
    for (partial, _) in staged {
        let _ = std::fs::remove_file(partial);
    }
}

/// Writes the thumbnails among `specs` (all of the cover's) that are not
/// there yet and are smaller than the cover: for a larger size, views draw
/// the original, which has all its pixels.
fn write_thumbnails(
    blob_id: BlobId,
    bytes: &[u8],
    mut specs: Vec<(PathBuf, ArtworkThumbnailSpec)>,
    mode: ThumbnailMode,
) -> AppResult<Vec<(PathBuf, PathBuf)>> {
    specs.retain(|(path, _)| !path.exists());
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let Some(ImageSize { width, height }) = image_size(bytes) else {
        log::warn!("skipping artwork thumbnails for blob_id={blob_id:?}: unreadable header");
        return Ok(Vec::new());
    };
    let Some(decoded_bytes) = decode_budget_bytes(width, height) else {
        log::warn!(
            "skipping artwork thumbnails for oversized cover blob_id={blob_id:?} ({width}x{height})"
        );
        return Ok(Vec::new());
    };
    let shortest = width.min(height);
    specs.retain(|(_, spec)| spec.edge_px < shortest);
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let _cpu = THUMBNAIL_WORKERS.acquire();
    let _budget = DECODE_BUDGET.acquire(decoded_bytes);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_THUMBNAIL_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_THUMBNAIL_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    let mut reader =
        match image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() {
            Ok(reader) => reader,
            Err(error) => {
                log::warn!("skipping artwork thumbnails for blob_id={blob_id:?}: {error}");
                return Ok(Vec::new());
            }
        };
    reader.limits(limits);
    let decoded = match reader.decode() {
        Ok(image) => image,
        Err(error) => {
            log::warn!("skipping artwork thumbnails for blob_id={blob_id:?}: {error}");
            return Ok(Vec::new());
        }
    };
    let image = if decoded.color().has_alpha() {
        image::DynamicImage::ImageRgba8(decoded.into_rgba8())
    } else {
        image::DynamicImage::ImageRgb8(decoded.into_rgb8())
    };
    let mut resizer = fast_image_resize::Resizer::new();
    let mut staged = Vec::new();
    // Largest first: each size is shrunk from the previous, smaller-than-the-
    // original image, which is much cheaper than resizing the original each time.
    specs.sort_by_key(|(_, spec)| std::cmp::Reverse(spec.edge_px));
    let mut previous: Option<image::DynamicImage> = None;
    for (path, spec) in specs {
        let failed = |error: &dyn std::fmt::Display| {
            AppError::Failed(format!(
                "failed to write artwork thumbnail {}: {error}",
                path.display()
            ))
        };
        let thumbnail = shrink(
            &mut resizer,
            previous.as_ref().unwrap_or(&image),
            spec.edge_px,
        )
        .map_err(|error| failed(&error))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                AppError::Failed(format!("failed to create {}: {error}", parent.display()))
            })?;
        }
        // Encoded in memory, so that a write error (a full disk) is
        // seen, not lost in a buffer dropped without its flush.
        let encoded = encode(&thumbnail, spec.format).map_err(|error| failed(&error))?;
        match mode {
            ThumbnailMode::Publish => {
                // Written aside, then renamed: views look for thumbnails while
                // they are written, and must not find one half done.
                let temp = unique_temp_thumbnail_path(&path);
                std::fs::write(&temp, encoded)
                    .and_then(|()| std::fs::rename(&temp, &path))
                    .map_err(|error| {
                        let _ = std::fs::remove_file(&temp);
                        failed(&error)
                    })?;
                invalidate_thumbnail(blob_id);
            }
            ThumbnailMode::Stage => {
                let partial = partial_thumbnail_path(&path);
                let temp = unique_temp_thumbnail_path(&path);
                std::fs::write(&temp, encoded)
                    .and_then(|()| std::fs::rename(&temp, &partial))
                    .map_err(|error| {
                        let _ = std::fs::remove_file(&temp);
                        failed(&error)
                    })?;
                staged.push((partial, path));
            }
        }
        previous = Some(thumbnail);
    }
    Ok(staged)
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

    /// The pixel size of an image's file, whatever its status.
    fn image(&self, blob: &BlobId) -> Option<ImageSize> {
        self.row(blob)?.image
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

/// Where a thumbnail is staged before settlement renames it to `path`. One
/// left by a stopped app is written over by the next attempt, and deleted with
/// the cover's thumbnails.
pub(crate) fn partial_thumbnail_path(path: &std::path::Path) -> PathBuf {
    let mut partial = path.to_path_buf().into_os_string();
    partial.push(".part");
    PathBuf::from(partial)
}

fn unique_temp_thumbnail_path(path: &std::path::Path) -> PathBuf {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let mut temp = path.to_path_buf().into_os_string();
    temp.push(format!(".{}.{n}.tmp", std::process::id()));
    PathBuf::from(temp)
}

/// `image` shrunk so that its shorter side is `edge` pixels, its proportions
/// kept, with a Lanczos filter.
fn shrink(
    resizer: &mut fast_image_resize::Resizer,
    image: &image::DynamicImage,
    edge: u32,
) -> Result<image::DynamicImage, fast_image_resize::ResizeError> {
    use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions};

    let scale = f64::from(edge) / f64::from(image.width().min(image.height()));
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    let mut shrunk =
        image::DynamicImage::new(side(image.width()), side(image.height()), image.color());
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .use_alpha(true);
    resizer.resize(image, &mut shrunk, &options)?;
    Ok(shrunk)
}

/// Composite 8-bit RGBA pixels onto an opaque black matte for JPEG output so
/// fully transparent pixels never expose hidden RGB and translucent edges
/// blend smoothly instead of becoming opaque.
fn composite_rgba_on_black(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((rgba.len() / 4) * 3);
    for px in rgba.chunks_exact(4) {
        let a = u16::from(px[3]);
        rgb.push(((u16::from(px[0]) * a + 127) / 255) as u8);
        rgb.push(((u16::from(px[1]) * a + 127) / 255) as u8);
        rgb.push(((u16::from(px[2]) * a + 127) / 255) as u8);
    }
    rgb
}

/// `image` is 8-bit RGB or RGBA; JPEG composites alpha onto an opaque black
/// matte, while PNG and WebP preserve alpha.
fn encode(image: &image::DynamicImage, format: ArtworkImageFormat) -> Result<Vec<u8>, String> {
    let format = match format {
        ArtworkImageFormat::Jpeg => {
            let side = |length: u32| u16::try_from(length).map_err(|error| error.to_string());
            let mut encoded = Vec::new();
            let encoder = jpeg_encoder::Encoder::new(&mut encoded, 85);
            if let Some(rgba) = image.as_rgba8() {
                let rgb = composite_rgba_on_black(rgba.as_raw());
                encoder
                    .encode(
                        &rgb,
                        side(image.width())?,
                        side(image.height())?,
                        jpeg_encoder::ColorType::Rgb,
                    )
                    .map_err(|error| error.to_string())?;
            } else {
                let rgb = image.to_rgb8();
                encoder
                    .encode(
                        rgb.as_raw(),
                        side(image.width())?,
                        side(image.height())?,
                        jpeg_encoder::ColorType::Rgb,
                    )
                    .map_err(|error| error.to_string())?;
            }
            return Ok(encoded);
        }
        ArtworkImageFormat::Png => image::ImageFormat::Png,
        ArtworkImageFormat::Webp => image::ImageFormat::WebP,
    };
    let mut encoded = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut encoded, format)
        .map_err(|error| error.to_string())?;
    Ok(encoded.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_composites_transparent_and_translucent_pixels_while_png_and_webp_preserve_alpha() {
        // 4x1 RGBA image:
        // (0,0): fully transparent with bright red hidden RGB -> must become black in JPEG
        // (1,0): half transparent pure red -> must blend to ~128 red in JPEG
        // (2,0): half transparent pure white -> must blend to ~128 gray in JPEG
        // (3,0): opaque green -> stays green
        let mut rgba = image::RgbaImage::new(4, 1);
        rgba.put_pixel(0, 0, image::Rgba([255, 0, 0, 0]));
        rgba.put_pixel(1, 0, image::Rgba([255, 0, 0, 128]));
        rgba.put_pixel(2, 0, image::Rgba([255, 255, 255, 128]));
        rgba.put_pixel(3, 0, image::Rgba([0, 255, 0, 255]));
        let src = image::DynamicImage::ImageRgba8(rgba);

        // Verify exact compositing helper first.
        let composited = composite_rgba_on_black(src.as_rgba8().unwrap().as_raw());
        assert_eq!(
            composited,
            vec![0, 0, 0, 128, 0, 0, 128, 128, 128, 0, 255, 0]
        );

        // Use larger 16x16 uniform blocks so JPEG chroma subsampling/DCT stays clean.
        let mut block = image::RgbaImage::new(32, 16);
        for y in 0..16 {
            for x in 0..16 {
                // Left half: fully transparent with hidden bright red.
                block.put_pixel(x, y, image::Rgba([255, 0, 0, 0]));
            }
            for x in 16..32 {
                // Right half: 50% transparent white (blends to mid-gray ~128, not 255).
                block.put_pixel(x, y, image::Rgba([255, 255, 255, 128]));
            }
        }
        let block_img = image::DynamicImage::ImageRgba8(block);

        let jpeg_bytes = encode(&block_img, ArtworkImageFormat::Jpeg).unwrap();
        let jpeg_decoded = image::load_from_memory(&jpeg_bytes).unwrap().to_rgb8();
        let left = jpeg_decoded.get_pixel(8, 8).0;
        let right = jpeg_decoded.get_pixel(24, 8).0;
        assert!(
            left[0] < 15 && left[1] < 15 && left[2] < 15,
            "fully transparent pixel leaked hidden RGB in JPEG: {left:?}"
        );
        assert!(
            (110..=145).contains(&right[0])
                && (110..=145).contains(&right[1])
                && (110..=145).contains(&right[2]),
            "partially transparent pixel was not composited onto matte in JPEG: {right:?}"
        );

        // PNG and WebP preserve full alpha.
        for format in [ArtworkImageFormat::Png, ArtworkImageFormat::Webp] {
            let encoded = encode(&block_img, format).unwrap();
            let decoded = image::load_from_memory(&encoded).unwrap().to_rgba8();
            assert_eq!(
                decoded.get_pixel(8, 8).0[3],
                0,
                "{format:?} dropped transparent alpha"
            );
            assert!(
                (120..=136).contains(&decoded.get_pixel(24, 8).0[3]),
                "{format:?} dropped translucent alpha: {:?}",
                decoded.get_pixel(24, 8).0
            );
        }
    }

    #[test]
    fn only_sizes_smaller_than_the_cover_are_written() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(300, 200)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let specs: Vec<_> = [32, 64, 128, 256, 512, 1024]
            .into_iter()
            .map(|edge_px| {
                let spec = ArtworkThumbnailSpec {
                    edge_px,
                    format: ArtworkImageFormat::Jpeg,
                };
                (dir.path().join(format!("{edge_px}.jpg")), spec)
            })
            .collect();
        write_thumbnails(
            BlobId([8; 32]),
            png.get_ref(),
            specs.clone(),
            ThumbnailMode::Publish,
        )
        .unwrap();
        let sizes: Vec<_> = specs
            .iter()
            .map(|(path, _)| image::image_dimensions(path).ok())
            .collect();
        // The shorter side is the edge; from 256 on, views draw the original.
        assert_eq!(
            sizes,
            [
                Some((48, 32)),
                Some((96, 64)),
                Some((192, 128)),
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn cascade_writes_every_size_with_the_right_dimensions() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2000, 1500)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let edges = [32u32, 64, 128, 256, 512, 1024];
        let specs: Vec<_> = edges
            .into_iter()
            .map(|edge_px| {
                let spec = ArtworkThumbnailSpec {
                    edge_px,
                    format: ArtworkImageFormat::Jpeg,
                };
                (dir.path().join(format!("{edge_px}.jpg")), spec)
            })
            .collect();
        write_thumbnails(
            BlobId([9; 32]),
            png.get_ref(),
            specs.clone(),
            ThumbnailMode::Publish,
        )
        .unwrap();
        for ((path, _), edge) in specs.iter().zip(edges) {
            let (width, height) = image::image_dimensions(path).unwrap();
            assert_eq!(height, edge);
            let expected = f64::from(edge) * 2000.0 / 1500.0;
            assert!(
                (f64::from(width) - expected).abs() <= 1.0,
                "{edge}: {width}"
            );
        }
    }

    #[test]
    fn oversized_cover_dimensions_skip_thumbnail_generation_without_decoding() {
        assert_eq!(decode_budget_bytes(6000, 6000), None);
        assert_eq!(decode_budget_bytes(0, 100), None);
        assert_eq!(decode_budget_bytes(20_000, 100), None);
        assert_eq!(decode_budget_bytes(4000, 4000), Some(64_000_000));
        assert_eq!(decode_budget_bytes(1000, 1000), Some(4_000_000));

        // Craft a valid PNG header claiming 6000x6000 pixels (tiny compressed bytes,
        // huge decoded footprint). `write_thumbnails` must skip without OOMing or writing.
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&6000u32.to_be_bytes());
        ihdr.extend_from_slice(&6000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&ihdr);
        png.extend_from_slice(&0u32.to_be_bytes()); // dummy CRC (dimensions only)

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("thumb.jpg");
        let staged = write_thumbnails(
            BlobId([7; 32]),
            &png,
            vec![(
                out.clone(),
                ArtworkThumbnailSpec {
                    edge_px: 256,
                    format: ArtworkImageFormat::Jpeg,
                },
            )],
            ThumbnailMode::Publish,
        )
        .unwrap();
        assert!(staged.is_empty());
        assert!(!out.exists());
    }
}
