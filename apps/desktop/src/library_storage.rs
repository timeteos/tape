use std::path::{Path, PathBuf};

use tape_app::{
    AppError, AppResult, ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageFuture,
    LibraryStorageService,
};
use tape_core::BlobId;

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

pub(crate) struct DesktopLibraryStorageService {
    files_root: PathBuf,
}

impl DesktopLibraryStorageService {
    pub(crate) fn new(files_root: impl Into<PathBuf>) -> Self {
        Self {
            files_root: files_root.into(),
        }
    }

    fn audio_root(&self) -> PathBuf {
        self.files_root.join("audio")
    }

    fn artwork_original_root(&self) -> PathBuf {
        self.files_root.join("artwork").join("original")
    }

    fn artwork_thumbnail_root(&self) -> PathBuf {
        self.files_root.join("artwork").join("thumbs")
    }
}

impl LibraryStorageService for DesktopLibraryStorageService {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
        Box::pin(async move {
            tokio::fs::create_dir_all(self.audio_root())
                .await
                .map_err(storage_error)?;
            tokio::fs::create_dir_all(self.artwork_original_root())
                .await
                .map_err(storage_error)?;
            tokio::fs::create_dir_all(self.artwork_thumbnail_root())
                .await
                .map_err(storage_error)?;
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
    AppError::new(format!("failed to prepare library storage: {error}"))
}
