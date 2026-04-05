use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::read_from_path;
use lofty::tag::ItemKey;
use tape_catalog::{ApplyOutcome, CatalogEngine};
use tape_core::{AlbumId, ArtistId, BlobId, TrackId, TrackRegistration, TrackSource};
use tape_store::{BlobCacheEntry, BlobCacheStatus, BlobStore, CatalogStore, StoreError};
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSummary {
    pub scanned_files: usize,
    pub audio_files: usize,
    pub imported_tracks: usize,
    pub refreshed_local_paths: usize,
    pub duplicate_paths: usize,
    pub ignored: Vec<IgnoredPath>,
    pub failures: Vec<FailedPath>,
    pub outcomes: Vec<ImportItemOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredPath {
    pub path: PathBuf,
    pub reason: IgnoreReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IgnoreReason {
    NonAudioExtension,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedPath {
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportItemOutcome {
    pub path: PathBuf,
    pub track_id: TrackId,
    pub blob_id: BlobId,
    pub title: String,
    pub kind: ImportOutcomeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcomeKind {
    ImportedTrack,
    AlreadyKnown,
    RefreshedLocalPath,
    DuplicatePath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    pub message: String,
}

impl ImportError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportError {}

pub async fn import_path<Store>(
    catalog: &CatalogEngine<Store>,
    path: impl AsRef<Path>,
) -> Result<ImportSummary, ImportError>
where
    Store: CatalogStore + BlobStore,
{
    let root = path.as_ref();
    let scan_paths = collect_scan_paths(root)?;
    let mut summary = ImportSummary {
        scanned_files: scan_paths.len(),
        audio_files: 0,
        imported_tracks: 0,
        refreshed_local_paths: 0,
        duplicate_paths: 0,
        ignored: Vec::new(),
        failures: Vec::new(),
        outcomes: Vec::new(),
    };

    for path in scan_paths {
        if !is_supported_audio_path(&path) {
            summary.ignored.push(IgnoredPath {
                path,
                reason: IgnoreReason::NonAudioExtension,
            });
            continue;
        }

        summary.audio_files += 1;

        match import_audio_file(catalog, &path).await {
            Ok(outcome) => {
                match outcome.kind {
                    ImportOutcomeKind::ImportedTrack => summary.imported_tracks += 1,
                    ImportOutcomeKind::RefreshedLocalPath => summary.refreshed_local_paths += 1,
                    ImportOutcomeKind::DuplicatePath => summary.duplicate_paths += 1,
                    ImportOutcomeKind::AlreadyKnown => {}
                }
                summary.outcomes.push(outcome);
            }
            Err(error) => summary.failures.push(FailedPath {
                path,
                message: error.message,
            }),
        }
    }

    Ok(summary)
}

async fn import_audio_file<Store>(
    catalog: &CatalogEngine<Store>,
    path: &Path,
) -> Result<ImportItemOutcome, ImportError>
where
    Store: CatalogStore + BlobStore,
{
    let path = canonicalize_path(path)?;
    let inspected = inspect_audio_file(&path)?;
    let existing_track = catalog
        .track(&inspected.track.track_id)
        .await
        .map_err(catalog_error)?;
    let existing_blob_entry = catalog
        .store()
        .read_blob_entry(&inspected.track.blob_id)
        .await
        .map_err(store_error)?;

    let kind = if existing_track.is_none() {
        match catalog
            .register_track(inspected.track.clone())
            .await
            .map_err(catalog_error)?
        {
            ApplyOutcome::Applied => {
                catalog
                    .store()
                    .upsert_blob_entry(&blob_entry_for_present_file(
                        &inspected.track.blob_id,
                        &path,
                        inspected.size_bytes,
                    ))
                    .await
                    .map_err(store_error)?;
                ImportOutcomeKind::ImportedTrack
            }
            ApplyOutcome::Duplicate => {
                classify_existing_blob(catalog, &path, &inspected, existing_blob_entry).await?
            }
        }
    } else {
        classify_existing_blob(catalog, &path, &inspected, existing_blob_entry).await?
    };

    Ok(ImportItemOutcome {
        path,
        track_id: inspected.track.track_id,
        blob_id: inspected.track.blob_id,
        title: inspected.track.title,
        kind,
    })
}

async fn classify_existing_blob<Store>(
    catalog: &CatalogEngine<Store>,
    path: &Path,
    inspected: &InspectedAudioFile,
    existing_blob_entry: Option<BlobCacheEntry>,
) -> Result<ImportOutcomeKind, ImportError>
where
    Store: CatalogStore + BlobStore,
{
    let Some(existing_blob_entry) = existing_blob_entry else {
        catalog
            .store()
            .upsert_blob_entry(&blob_entry_for_present_file(
                &inspected.track.blob_id,
                path,
                inspected.size_bytes,
            ))
            .await
            .map_err(store_error)?;
        return Ok(ImportOutcomeKind::RefreshedLocalPath);
    };

    if existing_blob_entry.local_path.as_deref() == Some(path) {
        return Ok(ImportOutcomeKind::AlreadyKnown);
    }

    let previous_path_exists = existing_blob_entry
        .local_path
        .as_ref()
        .is_some_and(|previous_path| previous_path.exists());

    if previous_path_exists {
        return Ok(ImportOutcomeKind::DuplicatePath);
    }

    catalog
        .store()
        .upsert_blob_entry(&blob_entry_for_present_file(
            &inspected.track.blob_id,
            path,
            inspected.size_bytes,
        ))
        .await
        .map_err(store_error)?;
    Ok(ImportOutcomeKind::RefreshedLocalPath)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InspectedAudioFile {
    track: TrackRegistration,
    size_bytes: u64,
}

fn inspect_audio_file(path: &Path) -> Result<InspectedAudioFile, ImportError> {
    let tagged_file = read_from_path(path)
        .map_err(|error| ImportError::new(format!("failed to read metadata: {error}")))?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());
    let blob_id = compute_blob_id(path)?;
    let title = tag
        .and_then(|tag| tag.title().map(|title| title.trim().to_owned()))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| fallback_title(path));
    let artist_name = tag
        .and_then(|tag| {
            tag.artist()
                .map(|artist| artist.trim().to_owned())
                .filter(|artist| !artist.is_empty())
                .or_else(|| {
                    tag.get_string(ItemKey::AlbumArtist)
                        .map(|artist| artist.trim().to_owned())
                        .filter(|artist| !artist.is_empty())
                })
        })
        .unwrap_or_else(|| "Unknown Artist".to_owned());
    let album_title = tag.and_then(|tag| {
        tag.album()
            .map(|album| album.trim().to_owned())
            .filter(|album| !album.is_empty())
    });
    let track_number = tag.and_then(|tag| tag.track());
    let disc_number = tag.and_then(|tag| tag.disk());
    let release_year = tag
        .and_then(|tag| tag.date().map(|timestamp| i32::from(timestamp.year)))
        .or_else(|| {
            tag.and_then(|tag| {
                tag.get_string(ItemKey::Year)
                    .and_then(|year| year.trim().parse::<i32>().ok())
            })
        });
    let duration_seconds = u32::try_from(tagged_file.properties().duration().as_secs()).ok();
    let artist_id = stable_named_id("artist", [&artist_name]);
    let album_id = album_title
        .as_deref()
        .map(|album| stable_named_id("album", [&artist_name, album]));
    let blob_hex = blob_id.0.trim_start_matches("blake3:");
    let size_bytes = std::fs::metadata(path)
        .map_err(|error| ImportError::new(format!("failed to read file metadata: {error}")))?
        .len();

    Ok(InspectedAudioFile {
        track: TrackRegistration {
            track_id: TrackId(format!("track:{blob_hex}")),
            blob_id: blob_id.clone(),
            title,
            album_id: album_id.map(AlbumId),
            album_title,
            artist_id: ArtistId(artist_id),
            artist_name,
            track_number,
            disc_number,
            release_year,
            duration_seconds,
            source: TrackSource::CachedBlob { blob_id },
        },
        size_bytes,
    })
}

fn compute_blob_id(path: &Path) -> Result<BlobId, ImportError> {
    let file = File::open(path)
        .map_err(|error| ImportError::new(format!("failed to open file for hashing: {error}")))?;
    let mut reader = BufReader::new(file);
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 16 * 1024];

    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| ImportError::new(format!("failed while hashing file: {error}")))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(BlobId(format!("blake3:{}", hasher.finalize().to_hex())))
}

fn blob_entry_for_present_file(blob_id: &BlobId, path: &Path, size_bytes: u64) -> BlobCacheEntry {
    BlobCacheEntry {
        blob_id: blob_id.clone(),
        status: BlobCacheStatus::Present,
        local_path: Some(path.to_path_buf()),
        size_bytes: Some(size_bytes),
    }
}

fn collect_scan_paths(root: &Path) -> Result<Vec<PathBuf>, ImportError> {
    let root = canonicalize_path(root)?;

    if root.is_file() {
        return Ok(vec![root]);
    }

    if !root.is_dir() {
        return Err(ImportError::new(format!(
            "import root is neither a file nor a directory: {}",
            root.display()
        )));
    }

    let mut paths = WalkDir::new(&root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_map(|entry| match entry {
            Ok(entry) if entry.file_type().is_file() => Some(Ok(entry.into_path())),
            Ok(_) => None,
            Err(error) => Some(Err(ImportError::new(format!(
                "failed to walk {}: {error}",
                root.display()
            )))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    Ok(paths)
}

fn canonicalize_path(path: &Path) -> Result<PathBuf, ImportError> {
    path.canonicalize()
        .map_err(|error| ImportError::new(format!("failed to resolve {}: {error}", path.display())))
}

fn is_supported_audio_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase()),
        Some(extension)
            if matches!(
                extension.as_str(),
                "aac" | "aiff" | "flac" | "m4a" | "mp3" | "mp4" | "ogg" | "opus" | "wav" | "wma"
            )
    )
}

fn fallback_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Unknown Title".to_owned())
}

fn stable_named_id<const N: usize>(prefix: &str, components: [&str; N]) -> String {
    let normalized = components
        .iter()
        .map(|component| component.trim().to_lowercase())
        .collect::<Vec<_>>()
        .join("\u{1f}");
    format!("{prefix}:{}", blake3::hash(normalized.as_bytes()).to_hex())
}

fn catalog_error(error: tape_catalog::CatalogError) -> ImportError {
    ImportError::new(format!("catalog error: {error:?}"))
}

fn store_error(error: StoreError) -> ImportError {
    ImportError::new(format!("store error: {error}"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use tape_store::InMemoryStore;
    use tempfile::tempdir;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[tokio::test]
    async fn imports_single_track_from_testdata() {
        let catalog = CatalogEngine::new("desktop", InMemoryStore::default());
        let path = workspace_root().join("testdata/simple_track/Hyper-Ballad.flac");

        let summary = import_path(&catalog, &path).await.unwrap();

        assert_eq!(summary.scanned_files, 1);
        assert_eq!(summary.audio_files, 1);
        assert_eq!(summary.imported_tracks, 1);
        assert!(summary.failures.is_empty());
        assert!(summary.ignored.is_empty());

        let track = catalog.list_tracks().await.unwrap().pop().unwrap();
        assert_eq!(track.title, "Hyper-Ballad");
        assert_eq!(track.artist_name, "Björk");
        assert_eq!(track.album_title.as_deref(), Some("Post"));
        assert_eq!(track.track_number, Some(2));
        assert_eq!(track.release_year, Some(1995));
        assert!(track.duration_seconds.is_some());

        let blob = catalog
            .store()
            .read_blob_entry(&track.blob_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(blob.status, BlobCacheStatus::Present);
        assert_eq!(blob.local_path, Some(path.canonicalize().unwrap()));
    }

    #[tokio::test]
    async fn recursive_import_ignores_non_audio_files() {
        let catalog = CatalogEngine::new("desktop", InMemoryStore::default());
        let path =
            workspace_root().join("testdata/full_albums/LCD Soundsystem - This Is Happening");

        let summary = import_path(&catalog, &path).await.unwrap();

        assert_eq!(summary.imported_tracks, 9);
        assert!(summary.failures.is_empty());
        assert_eq!(summary.ignored.len(), 3);
        assert!(
            summary
                .ignored
                .iter()
                .all(|ignored| ignored.reason == IgnoreReason::NonAudioExtension)
        );
    }

    #[tokio::test]
    async fn renaming_a_file_refreshes_the_local_blob_path() {
        let directory = tempdir().unwrap();
        let original = directory.path().join("01 Hyper-Ballad.flac");
        let renamed = directory.path().join("02 Hyper-Ballad (renamed).flac");
        fs::copy(
            workspace_root().join("testdata/simple_track/Hyper-Ballad.flac"),
            &original,
        )
        .unwrap();

        let catalog = CatalogEngine::new("desktop", InMemoryStore::default());
        let first = import_path(&catalog, directory.path()).await.unwrap();
        assert_eq!(first.imported_tracks, 1);

        fs::rename(&original, &renamed).unwrap();

        let second = import_path(&catalog, directory.path()).await.unwrap();
        assert_eq!(second.imported_tracks, 0);
        assert_eq!(second.refreshed_local_paths, 1);
        assert_eq!(second.duplicate_paths, 0);

        let track = catalog.list_tracks().await.unwrap().pop().unwrap();
        let blob = catalog
            .store()
            .read_blob_entry(&track.blob_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(blob.local_path, Some(renamed.canonicalize().unwrap()));
    }

    #[tokio::test]
    async fn duplicate_files_are_reported_without_creating_duplicate_tracks() {
        let directory = tempdir().unwrap();
        let first_copy = directory.path().join("a.mp3");
        let second_copy = directory.path().join("b.mp3");
        fs::copy(
            workspace_root().join("testdata/simple_track/Pale Blue - Dive.mp3"),
            &first_copy,
        )
        .unwrap();
        fs::copy(
            workspace_root().join("testdata/simple_track/Pale Blue - Dive.mp3"),
            &second_copy,
        )
        .unwrap();

        let catalog = CatalogEngine::new("desktop", InMemoryStore::default());
        let summary = import_path(&catalog, directory.path()).await.unwrap();

        assert_eq!(summary.imported_tracks, 1);
        assert_eq!(summary.duplicate_paths, 1);
        assert_eq!(catalog.list_tracks().await.unwrap().len(), 1);
    }
}
