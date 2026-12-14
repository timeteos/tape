//! The files under a folder that may be audio, found by one walk of its
//! folders: no file is opened.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tape_core::import::{ImportError, Source};
use walkdir::WalkDir;

/// Extensions of the audio files the copy may be made of; it tells the
/// format by the content.
const AUDIO: &[&str] = &["flac", "m4a", "m4b", "mp3", "mp4", "wav"];

/// Extensions of audio formats the copy cannot be made of, and their names:
/// such files are listed apart, so that the user is told they are not
/// imported rather than not see them.
const UNSUPPORTED: &[(&str, &str)] = &[
    ("aac", "Raw AAC (.aac)"),
    ("aif", "AIFF"),
    ("aiff", "AIFF"),
    ("ape", "Monkey's Audio"),
    ("mka", "Matroska audio"),
    ("oga", "Ogg"),
    ("ogg", "Ogg"),
    ("opus", "Opus"),
    ("webm", "WebM"),
    ("wma", "WMA"),
    ("wv", "WavPack"),
];

/// The name of the format of `path` if its extension says it cannot be
/// imported.
pub(crate) fn unsupported_format(path: &Path) -> Option<&'static str> {
    let extension = extension(path)?;
    UNSUPPORTED
        .iter()
        .find(|(unsupported, _)| *unsupported == extension)
        .map(|(_, name)| *name)
}

/// What [`list`] found.
pub(crate) struct Listing {
    pub(crate) sources: Vec<Source>,
    /// Audio files of a format that cannot be imported, with its name.
    pub(crate) unsupported: Vec<(PathBuf, &'static str)>,
}

/// Names of a folder's cover, best first.
const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "artwork"];
const COVER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif"];

/// The files under `root` (or `root` itself, if it is a file) that may be
/// audio, and those of an audio format that cannot be imported, each sorted
/// by path. Links are followed (a loop is skipped), folders that cannot be
/// read are skipped.
pub(crate) fn list(root: &Path) -> Result<Listing, ImportError> {
    let root = root
        .canonicalize()
        .map_err(|error| ImportError::Failed(format!("cannot open {}: {error}", root.display())))?;

    let mut audio = Vec::new();
    let mut unsupported = Vec::new();
    // For each folder, its cover and that cover's rank.
    let mut covers: HashMap<PathBuf, (usize, PathBuf)> = HashMap::new();
    for entry in WalkDir::new(&root).follow_links(true).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(extension) = extension(path) else {
            continue;
        };
        if AUDIO.contains(&extension.as_str()) {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            audio.push((path.to_owned(), metadata.len(), metadata.modified().ok()));
        } else if let Some(format) = unsupported_format(path) {
            unsupported.push((path.to_owned(), format));
        } else if let Some(rank) = cover_rank(path, &extension)
            && let Some(folder) = path.parent()
        {
            let best = covers.get(folder).is_some_and(|(best, _)| *best <= rank);
            if !best {
                covers.insert(folder.to_owned(), (rank, path.to_owned()));
            }
        }
    }

    // A single file given as root: its folder was not walked.
    if root.is_file()
        && let Some(folder) = root.parent()
        && let Some((rank, cover)) = folder_cover(folder)
    {
        covers.insert(folder.to_owned(), (rank, cover));
    }

    let mut sources: Vec<Source> = audio
        .into_iter()
        .map(|(path, size, modified)| Source {
            folder_cover: path
                .parent()
                .and_then(|folder| covers.get(folder))
                .map(|(_, cover)| cover.clone()),
            path,
            size,
            modified: modified.unwrap_or(SystemTime::UNIX_EPOCH),
        })
        .collect();
    sources.sort_by(|a, b| a.path.cmp(&b.path));
    unsupported.sort();
    Ok(Listing {
        sources,
        unsupported,
    })
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
}

/// How good a cover `path` is, if it is one: lower is better.
fn cover_rank(path: &Path, extension: &str) -> Option<usize> {
    if !COVER_EXTENSIONS.contains(&extension) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.trim().to_ascii_lowercase();
    COVER_NAMES.iter().position(|name| *name == stem)
}

/// Build a referenced audio source, looking up each parent folder's cover once.
pub(crate) fn referenced_source(
    path: &Path,
    metadata: &std::fs::Metadata,
    covers: &mut HashMap<PathBuf, Option<PathBuf>>,
) -> Source {
    let parent = path.parent().unwrap_or(Path::new("."));
    let cover = covers
        .entry(parent.to_owned())
        .or_insert_with(|| folder_cover(parent).map(|(_, path)| path));
    Source {
        path: path.to_owned(),
        size: metadata.len(),
        modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        folder_cover: cover.clone(),
    }
}

/// The best cover in one folder; shared by single-file and playlist scans.
fn folder_cover(folder: &Path) -> Option<(usize, PathBuf)> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let extension = extension(&path)?;
            let rank = cover_rank(&path, &extension)?;
            path.is_file().then_some((rank, path))
        })
        .min()
}
