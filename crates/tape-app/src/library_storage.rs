use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tape_core::BlobId;

use crate::AppResult;

pub type LibraryStorageFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtworkImageFormat {
    Jpeg,
    Png,
    Webp,
}

impl ArtworkImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArtworkThumbnailSpec {
    pub edge_px: u32,
    pub format: ArtworkImageFormat,
}

pub trait LibraryStorageService: Send + Sync {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>>;

    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec>;

    fn audio_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf;

    fn audio_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String;

    fn artwork_original_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf;

    fn artwork_original_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String;

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf;

    fn artwork_thumbnail_uri(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> String;
}
