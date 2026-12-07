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
    /// The thumbnails made of a cover: powers of two, the edge being the
    /// cover's shorter side, so that for any size a cover is drawn at, up to
    /// 1024 pixels, a file is at least that big and less than twice it.
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        [32, 64, 128, 256, 512, 1024]
            .into_iter()
            .map(|edge_px| ArtworkThumbnailSpec {
                edge_px,
                format: ArtworkImageFormat::Jpeg,
            })
            .collect()
    }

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
