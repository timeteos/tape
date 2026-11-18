use std::path::PathBuf;

use tape_core::BlobId;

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
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec>;

    fn audio_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf;

    fn artwork_original_path(&self, blob_id: &BlobId, file_extension: Option<&str>) -> PathBuf;

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf;

    /// The folders of the app's files watched for files deleted or moved
    /// away behind its back (`files::watch`): none by default, where nothing
    /// else touches them.
    fn watched_folders(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}
