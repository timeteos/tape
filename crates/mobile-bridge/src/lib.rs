pub mod commands;
pub mod dto;
#[cfg(target_os = "android")]
pub mod playback;

#[cfg(target_os = "android")]
mod android;

use std::num::TryFromIntError;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use commands::MobileBridge;
pub use dto::{AppDto, AppStateDto};
use tape_app::{
    AppError, AppResult, ArtworkImageFormat, ArtworkThumbnailSpec, AudioBackendFactory,
    LibraryStorageFuture, LibraryStorageService, TapeApp, TapeAppConfig, TapeAppServices,
};
use tape_core::BlobId;
use tape_playback::{AudioBackend, DummyAudioBackend};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileBridgeError {
    message: String,
}

impl MobileBridgeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for MobileBridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MobileBridgeError {}

impl From<AppError> for MobileBridgeError {
    fn from(value: AppError) -> Self {
        Self::new(value.message)
    }
}

impl From<TryFromIntError> for MobileBridgeError {
    fn from(value: TryFromIntError) -> Self {
        Self::new(format!("integer conversion failed: {value}"))
    }
}

pub type MobileBridgeResult<T> = Result<T, MobileBridgeError>;

pub fn open_android_app_shell(
    config: TapeAppConfig,
    cache_root: impl Into<std::path::PathBuf>,
) -> MobileBridgeResult<MobileBridge> {
    let cache_root = cache_root.into();
    let files_root = config.files_path.clone();
    let app = TapeApp::open_with_services(
        config,
        TapeAppServices {
            library_storage: Arc::new(MobileLibraryStorageService::new(
                files_root,
                cache_root.join("artwork"),
            )),
            audio_backend: Arc::new(MobileAudioBackendFactory),
            // The default fetcher downloads in the foreground for now; the
            // system's background downloader later (ADR 0005).
            ..TapeAppServices::default()
        },
    )?;
    Ok(MobileBridge::new(app))
}

struct MobileAudioBackendFactory;

impl AudioBackendFactory for MobileAudioBackendFactory {
    fn create(&self) -> Result<Box<dyn AudioBackend>, AppError> {
        #[cfg(target_os = "android")]
        {
            Ok(Box::new(playback::AndroidMedia3AudioBackend::new()))
        }

        #[cfg(not(target_os = "android"))]
        {
            Ok(Box::new(DummyAudioBackend::default()))
        }
    }
}

const THUMBNAILS: &[ArtworkThumbnailSpec] = &[
    ArtworkThumbnailSpec {
        edge_px: 64,
        format: ArtworkImageFormat::Jpeg,
    },
    ArtworkThumbnailSpec {
        edge_px: 256,
        format: ArtworkImageFormat::Jpeg,
    },
    ArtworkThumbnailSpec {
        edge_px: 512,
        format: ArtworkImageFormat::Jpeg,
    },
];

struct MobileLibraryStorageService {
    files_root: PathBuf,
    artwork_cache_root: PathBuf,
}

impl MobileLibraryStorageService {
    fn new(files_root: impl Into<PathBuf>, artwork_cache_root: impl Into<PathBuf>) -> Self {
        Self {
            files_root: files_root.into(),
            artwork_cache_root: artwork_cache_root.into(),
        }
    }

    fn audio_root(&self) -> PathBuf {
        self.files_root.join("audio")
    }

    fn artwork_original_root(&self) -> PathBuf {
        self.files_root.join("artwork").join("original")
    }

    fn artwork_thumbnail_root(&self) -> PathBuf {
        self.artwork_cache_root.join("thumbs")
    }
}

impl LibraryStorageService for MobileLibraryStorageService {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
        Box::pin(async move {
            std::fs::create_dir_all(self.audio_root()).map_err(storage_error)?;
            std::fs::create_dir_all(self.artwork_original_root()).map_err(storage_error)?;
            std::fs::create_dir_all(self.artwork_thumbnail_root()).map_err(storage_error)?;
            Ok(())
        })
    }

    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        THUMBNAILS.to_vec()
    }

    fn audio_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf {
        blob_path(&self.audio_root(), blob_id, file_extension)
    }

    fn audio_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
        file_uri(&self.audio_path(blob_id, file_extension))
    }

    fn artwork_original_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf {
        blob_path(&self.artwork_original_root(), blob_id, file_extension)
    }

    fn artwork_original_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
        file_uri(&self.artwork_original_path(blob_id, file_extension))
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf {
        let stem = blob_stem(blob_id);
        let name = format!("{stem}.{}", spec.format.extension());
        self.artwork_thumbnail_root()
            .join(spec.edge_px.to_string())
            .join(prefix_dir(&stem))
            .join(name)
    }

    fn artwork_thumbnail_uri(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> String {
        file_uri(&self.artwork_thumbnail_path(blob_id, spec))
    }
}

fn blob_path(root: &Path, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf {
    let stem = blob_stem(blob_id);
    let name = match clean_extension(file_extension) {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.clone(),
    };
    root.join(prefix_dir(&stem)).join(name)
}

fn blob_stem(blob_id: &BlobId) -> String {
    let stem = blob_id
        .0
        .strip_prefix("blake3:")
        .unwrap_or(blob_id.0.as_str())
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || *character == '-' || *character == '_'
        })
        .collect::<String>();

    if stem.is_empty() {
        "blob".to_owned()
    } else {
        stem
    }
}

fn prefix_dir(stem: &str) -> String {
    stem.chars().take(2).collect::<String>()
}

fn clean_extension(extension: Option<&str>) -> Option<String> {
    let extension = extension?.trim().trim_start_matches('.');
    if extension.is_empty() {
        return None;
    }

    Some(
        extension
            .chars()
            .filter(|character| character.is_ascii_alphanumeric())
            .collect(),
    )
    .filter(|extension: &String| !extension.is_empty())
}

fn file_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn storage_error(error: std::io::Error) -> AppError {
    AppError::new(format!("failed to prepare mobile library storage: {error}"))
}
