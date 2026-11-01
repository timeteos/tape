use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::read_from_path;
use lofty::tag::ItemKey;
use tape_core::legacy::{TrackRegistration, TrackSource};
use tape_core::{AlbumId, ArtistId, BlobId, TrackId};
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    pub root: PathBuf,
    pub scanned_files: usize,
    pub audio_files: usize,
    pub tracks: Vec<ImportTrackCandidate>,
    pub ignored: Vec<IgnoredPath>,
    pub failures: Vec<FailedPath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportScanProgress {
    pub root: PathBuf,
    pub processed_files: usize,
    pub total_files: usize,
    pub audio_files: usize,
    pub candidates: usize,
    pub ignored: usize,
    pub failures: usize,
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
pub struct ImportTrackCandidate {
    pub source_path: PathBuf,
    pub track: TrackRegistration,
    pub blob: BlobImportCandidate,
    pub artwork: Option<ArtworkImportCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobImportCandidate {
    pub blob_id: BlobId,
    pub source_path: PathBuf,
    pub size_bytes: u64,
    pub file_extension: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkImportCandidate {
    pub blob_id: BlobId,
    pub source: ArtworkSource,
    pub file_extension: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtworkSource {
    Embedded {
        audio_path: PathBuf,
        picture_index: usize,
    },
    Sidecar {
        path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkBlob {
    pub blob_id: BlobId,
    pub bytes: Vec<u8>,
    pub file_extension: Option<String>,
    pub size_bytes: u64,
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

pub fn scan_path(path: impl AsRef<Path>) -> Result<ImportPlan, ImportError> {
    scan_path_with_progress(path, |_| {})
}

pub fn scan_path_with_progress(
    path: impl AsRef<Path>,
    mut on_progress: impl FnMut(ImportScanProgress),
) -> Result<ImportPlan, ImportError> {
    let root = path.as_ref();
    let scan_paths = collect_scan_paths(root)?;
    let total_files = scan_paths.len();
    let mut plan = ImportPlan {
        root: canonicalize_path(root)?,
        scanned_files: total_files,
        audio_files: 0,
        tracks: Vec::new(),
        ignored: Vec::new(),
        failures: Vec::new(),
    };

    for (index, path) in scan_paths.into_iter().enumerate() {
        if !is_supported_audio_path(&path) {
            plan.ignored.push(IgnoredPath {
                path,
                reason: IgnoreReason::NonAudioExtension,
            });
            continue;
        }

        plan.audio_files += 1;

        match inspect_import_candidate(&path) {
            Ok(candidate) => plan.tracks.push(candidate),
            Err(error) => plan.failures.push(FailedPath {
                path,
                message: error.message,
            }),
        }

        on_progress(ImportScanProgress {
            root: plan.root.clone(),
            processed_files: index + 1,
            total_files,
            audio_files: plan.audio_files,
            candidates: plan.tracks.len(),
            ignored: plan.ignored.len(),
            failures: plan.failures.len(),
        });
    }

    Ok(plan)
}

pub fn read_artwork(candidate: &ArtworkImportCandidate) -> Result<ArtworkBlob, ImportError> {
    let bytes = match &candidate.source {
        ArtworkSource::Embedded {
            audio_path,
            picture_index,
        } => read_embedded_artwork(audio_path, *picture_index)?,
        ArtworkSource::Sidecar { path } => std::fs::read(path).map_err(|error| {
            ImportError::new(format!(
                "failed to read artwork {}: {error}",
                path.display()
            ))
        })?,
    };
    let blob_id = compute_bytes_blob_id(&bytes);
    if blob_id != candidate.blob_id {
        return Err(ImportError::new(format!(
            "artwork changed while importing: expected {}, found {}",
            candidate.blob_id.0, blob_id.0
        )));
    }

    Ok(ArtworkBlob {
        blob_id,
        file_extension: candidate.file_extension.clone(),
        size_bytes: bytes.len() as u64,
        bytes,
    })
}

fn inspect_import_candidate(path: &Path) -> Result<ImportTrackCandidate, ImportError> {
    let path = canonicalize_path(path)?;
    let inspected = inspect_audio_file(&path)?;
    let artwork = inspect_artwork(&path, &inspected.tagged_file)?;

    Ok(ImportTrackCandidate {
        source_path: path.clone(),
        blob: BlobImportCandidate {
            blob_id: inspected.track.blob_id.clone(),
            source_path: path,
            size_bytes: inspected.size_bytes,
            file_extension: inspected.file_extension,
        },
        track: inspected.track,
        artwork,
    })
}

struct InspectedAudioFile {
    track: TrackRegistration,
    tagged_file: lofty::file::TaggedFile,
    size_bytes: u64,
    file_extension: Option<String>,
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
    let file_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase());

    Ok(InspectedAudioFile {
        track: TrackRegistration {
            track_id: TrackId(format!("track:{blob_hex}")),
            blob_id: blob_id.clone(),
            blob_size_bytes: size_bytes,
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
        tagged_file,
        size_bytes,
        file_extension,
    })
}

fn inspect_artwork(
    audio_path: &Path,
    tagged_file: &lofty::file::TaggedFile,
) -> Result<Option<ArtworkImportCandidate>, ImportError> {
    if let Some(candidate) = embedded_artwork_candidate(audio_path, tagged_file) {
        return Ok(Some(candidate));
    }

    sidecar_artwork_candidate(audio_path)
}

fn embedded_artwork_candidate(
    audio_path: &Path,
    tagged_file: &lofty::file::TaggedFile,
) -> Option<ArtworkImportCandidate> {
    let selected = tagged_file
        .tags()
        .iter()
        .flat_map(|tag| tag.pictures())
        .enumerate()
        .find(|(_, picture)| picture.pic_type() == PictureType::CoverFront)
        .or_else(|| {
            tagged_file
                .tags()
                .iter()
                .flat_map(|tag| tag.pictures())
                .enumerate()
                .next()
        })?;

    let (picture_index, picture) = selected;
    artwork_candidate_from_picture(audio_path, picture_index, picture)
}

fn artwork_candidate_from_picture(
    audio_path: &Path,
    picture_index: usize,
    picture: &Picture,
) -> Option<ArtworkImportCandidate> {
    let data = picture.data();
    if data.is_empty() {
        return None;
    }

    Some(ArtworkImportCandidate {
        blob_id: compute_bytes_blob_id(data),
        source: ArtworkSource::Embedded {
            audio_path: audio_path.to_owned(),
            picture_index,
        },
        file_extension: picture
            .mime_type()
            .and_then(MimeType::ext)
            .or_else(|| image_extension_from_bytes(data))
            .map(str::to_owned),
        size_bytes: data.len() as u64,
    })
}

fn sidecar_artwork_candidate(
    audio_path: &Path,
) -> Result<Option<ArtworkImportCandidate>, ImportError> {
    let Some(directory) = audio_path.parent() else {
        return Ok(None);
    };

    let mut candidates = std::fs::read_dir(directory)
        .map_err(|error| {
            ImportError::new(format!(
                "failed to read artwork directory {}: {error}",
                directory.display()
            ))
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_supported_sidecar_artwork_path(path))
        .collect::<Vec<_>>();
    candidates.sort();

    let Some(path) = candidates.into_iter().next() else {
        return Ok(None);
    };
    let bytes = std::fs::read(&path).map_err(|error| {
        ImportError::new(format!(
            "failed to read artwork {}: {error}",
            path.display()
        ))
    })?;

    Ok(Some(ArtworkImportCandidate {
        blob_id: compute_bytes_blob_id(&bytes),
        source: ArtworkSource::Sidecar { path: path.clone() },
        file_extension: path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase()),
        size_bytes: bytes.len() as u64,
    }))
}

fn read_embedded_artwork(audio_path: &Path, picture_index: usize) -> Result<Vec<u8>, ImportError> {
    let tagged_file = read_from_path(audio_path).map_err(|error| {
        ImportError::new(format!(
            "failed to read artwork metadata from {}: {error}",
            audio_path.display()
        ))
    })?;

    let Some(picture) = tagged_file
        .tags()
        .iter()
        .flat_map(|tag| tag.pictures())
        .nth(picture_index)
    else {
        return Err(ImportError::new(format!(
            "embedded artwork {picture_index} not found in {}",
            audio_path.display()
        )));
    };

    Ok(picture.data().to_vec())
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

fn compute_bytes_blob_id(bytes: &[u8]) -> BlobId {
    BlobId(format!("blake3:{}", blake3::hash(bytes).to_hex()))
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

fn is_supported_sidecar_artwork_path(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    let stem = stem.trim().to_ascii_lowercase();
    if !matches!(
        stem.as_str(),
        "album" | "artwork" | "cover" | "folder" | "front"
    ) {
        return false;
    }

    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase()),
        Some(extension)
            if matches!(extension.as_str(), "gif" | "jpg" | "jpeg" | "png" | "webp")
    )
}

fn image_extension_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("webp"),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use tempfile::tempdir;

    /// The repository root, found by walking up from this crate until `testdata/`
    /// appears, so the helper survives crates moving between folders.
    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|dir| dir.join("testdata").is_dir())
            .expect("testdata/ not found above the crate")
            .to_path_buf()
    }

    #[test]
    fn scans_single_track_from_testdata() {
        let path = workspace_root().join("testdata/simple_track/Hyper-Ballad.flac");

        let plan = scan_path(&path).unwrap();

        assert_eq!(plan.scanned_files, 1);
        assert_eq!(plan.audio_files, 1);
        assert_eq!(plan.tracks.len(), 1);
        assert!(plan.failures.is_empty());
        assert!(plan.ignored.is_empty());

        let candidate = &plan.tracks[0];
        assert_eq!(candidate.track.title, "Hyper-Ballad");
        assert_eq!(candidate.track.artist_name, "Björk");
        assert_eq!(candidate.track.album_title.as_deref(), Some("Post"));
        assert_eq!(candidate.track.track_number, Some(2));
        assert_eq!(candidate.track.release_year, Some(1995));
        assert!(candidate.track.duration_seconds.is_some());
        assert_eq!(candidate.blob.source_path, path.canonicalize().unwrap());
        assert_eq!(candidate.blob.file_extension.as_deref(), Some("flac"));
    }

    #[test]
    fn recursive_scan_ignores_non_audio_files() {
        let path =
            workspace_root().join("testdata/full_albums/LCD Soundsystem - This Is Happening");

        let plan = scan_path(&path).unwrap();

        assert_eq!(plan.tracks.len(), 9);
        assert!(plan.failures.is_empty());
        assert_eq!(plan.ignored.len(), 3);
        assert!(
            plan.ignored
                .iter()
                .all(|ignored| ignored.reason == IgnoreReason::NonAudioExtension)
        );
    }

    #[test]
    fn renamed_file_keeps_the_same_blob_id() {
        let directory = tempdir().unwrap();
        let original = directory.path().join("01 Hyper-Ballad.flac");
        let renamed = directory.path().join("02 Hyper-Ballad (renamed).flac");
        fs::copy(
            workspace_root().join("testdata/simple_track/Hyper-Ballad.flac"),
            &original,
        )
        .unwrap();

        let first = scan_path(directory.path()).unwrap();
        assert_eq!(first.tracks.len(), 1);
        let first_blob_id = first.tracks[0].blob.blob_id.clone();

        fs::rename(&original, &renamed).unwrap();

        let second = scan_path(directory.path()).unwrap();
        assert_eq!(second.tracks.len(), 1);
        assert_eq!(second.tracks[0].blob.blob_id, first_blob_id);
        assert_eq!(
            second.tracks[0].source_path,
            renamed.canonicalize().unwrap()
        );
    }

    #[test]
    fn duplicate_files_have_the_same_blob_id() {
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

        let plan = scan_path(directory.path()).unwrap();

        assert_eq!(plan.tracks.len(), 2);
        assert_eq!(plan.tracks[0].blob.blob_id, plan.tracks[1].blob.blob_id);
    }

    #[test]
    fn scan_tracks_sidecar_artwork() {
        let directory = tempdir().unwrap();
        let audio = directory.path().join("track.flac");
        let artwork = directory.path().join("cover.jpg");
        let artwork_bytes = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0];
        fs::copy(
            workspace_root().join("testdata/simple_track/Hyper-Ballad.flac"),
            &audio,
        )
        .unwrap();
        fs::write(&artwork, artwork_bytes).unwrap();

        let plan = scan_path(directory.path()).unwrap();

        assert_eq!(plan.tracks.len(), 1);
        let artwork_candidate = plan.tracks[0].artwork.as_ref().unwrap();
        assert_eq!(artwork_candidate.file_extension.as_deref(), Some("jpg"));
        assert_eq!(
            artwork_candidate.blob_id,
            BlobId(format!("blake3:{}", blake3::hash(&artwork_bytes).to_hex()))
        );
        let artwork_blob = read_artwork(artwork_candidate).unwrap();
        assert_eq!(artwork_blob.bytes, artwork_bytes);
    }
}
