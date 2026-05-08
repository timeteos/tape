use std::fs;
use std::path::{Path, PathBuf};

use lofty::picture::PictureType;
use lofty::prelude::TaggedFileExt;
use lofty::read_from_path;
use tape_core::BlobId;

pub(crate) fn resolve_track_artwork_path(
    track_blob_id: &BlobId,
    audio_path: &Path,
    artwork_cache_dir: &Path,
) -> Option<PathBuf> {
    resolve_embedded_artwork_path(track_blob_id, audio_path, artwork_cache_dir)
        .or_else(|| find_sidecar_artwork_path(audio_path))
}

pub(crate) fn cached_track_artwork_path(
    track_blob_id: &BlobId,
    artwork_cache_dir: &Path,
) -> Option<PathBuf> {
    let cache_key = artwork_cache_key(track_blob_id);
    let entries = fs::read_dir(artwork_cache_dir).ok()?;

    for entry in entries {
        let path = entry.ok()?.path();
        if !path.is_file() {
            continue;
        }

        if path.file_stem().and_then(|stem| stem.to_str()) == Some(cache_key.as_str()) {
            return Some(path);
        }
    }

    None
}

fn resolve_embedded_artwork_path(
    track_blob_id: &BlobId,
    audio_path: &Path,
    artwork_cache_dir: &Path,
) -> Option<PathBuf> {
    let tagged_file = read_from_path(audio_path).ok()?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())?;
    let picture = tag
        .get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())?;
    let extension = picture
        .mime_type()
        .and_then(|mime_type| mime_type.ext())
        .unwrap_or("img");

    fs::create_dir_all(artwork_cache_dir).ok()?;

    let cache_key = artwork_cache_key(track_blob_id);
    let cached_path = artwork_cache_dir.join(format!("{cache_key}.{extension}"));

    if cached_path.exists() {
        return Some(cached_path);
    }

    fs::write(&cached_path, picture.data()).ok()?;
    Some(cached_path)
}

fn artwork_cache_key(track_blob_id: &BlobId) -> String {
    track_blob_id
        .0
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

pub(crate) fn find_sidecar_artwork_path(audio_path: &Path) -> Option<PathBuf> {
    let parent = audio_path.parent()?;
    let candidates = ["folder", "cover", "front"];

    for entry in fs::read_dir(parent).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_file() {
            continue;
        }

        let path = entry.path();
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();

        if candidates.contains(&stem.as_str())
            && matches!(extension.as_str(), "jpg" | "jpeg" | "png")
        {
            return Some(path);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_track_artwork_path_finds_any_cached_extension() {
        let directory = tempfile::tempdir().unwrap();
        let blob_id = BlobId("blake3:abc123".to_owned());
        let cached_path = directory.path().join("blake3_abc123.webp");
        std::fs::write(&cached_path, b"cached").unwrap();

        assert_eq!(
            cached_track_artwork_path(&blob_id, directory.path()),
            Some(cached_path)
        );
    }

    #[test]
    fn cached_track_artwork_path_ignores_missing_cache() {
        let directory = tempfile::tempdir().unwrap();
        let blob_id = BlobId("blake3:abc123".to_owned());

        assert_eq!(cached_track_artwork_path(&blob_id, directory.path()), None);
    }
}
