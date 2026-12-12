//! Local M3U/M3U8 discovery. Playlists are read once; entries never recurse
//! into playlists or access the network.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use tape_core::import::{ArtistImage, ArtistImageKind, ImportError, ImportPlan, Playlist};
use walkdir::WalkDir;

fn is_playlist(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("m3u") || s.eq_ignore_ascii_case("m3u8"))
}

/// Read UTF-8 M3U (also M3U8), with BOM/CRLF accepted. Relative entries are
/// kept as written. `scan` resolves them against the playlist's folder and
/// checks local file existence; `prepare` validates supported audio.
pub fn read_playlist(path: &Path) -> Result<Playlist, ImportError> {
    let fail = |error: String| ImportError::Failed(format!("{}: {error}", path.display()));
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| fail(e.to_string()))?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fail(e.to_string()))?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(fail("Playlist exceeds 8 MiB".into()));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| fail("Playlist must be UTF-8".into()))?;
    let mut name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut tracks = Vec::new();
    let mut description = None;
    let mut artwork_name = None;
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if index >= 200_000 {
            return Err(fail("Too many playlist lines".into()));
        }
        if let Some(title) = line.trim_start().strip_prefix("#PLAYLIST:") {
            if !title.is_empty() {
                name = title.to_owned();
            }
            continue;
        }
        let line = line.trim();
        if let Some(value) = line.strip_prefix("#TAPE-DESCRIPTION:") {
            description = Some(value.to_owned());
            continue;
        }
        if let Some(value) = line.strip_prefix("#TAPE-IMAGE:") {
            artwork_name = Some(value);
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        tracks.push(PathBuf::from(line));
    }
    // It becomes a tag's name: cut to the longest a tag can have.
    let mut name: String = name
        .chars()
        .take(tape_core::ops::MAX_TAG_NAME_CHARS)
        .collect();
    if name.is_empty() {
        name = "Playlist".into();
    }
    let image = match artwork_name {
        Some(name) => {
            // A portable sibling filename. Never resolve a path supplied in the comment.
            (!name.is_empty()
                && !matches!(name, "." | "..")
                && !name.contains(['/', '\\', ':'])
                && !name.chars().any(char::is_control))
            .then(|| path.with_file_name(name))
        }
        None => path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| {
                let image = path.with_file_name(format!("tag_{stem}.jpg"));
                image.is_file().then_some(image)
            }),
    };
    Ok(Playlist {
        description,
        image,
        path: path.to_owned(),
        name,
        tracks,
    })
}

fn remote_or_uri(entry: &Path) -> bool {
    let text = entry.to_string_lossy();
    if text.starts_with("//") || text.starts_with("\\\\") {
        return true;
    }
    // A Windows drive prefix is a filesystem path, not a URI scheme.
    if text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && text.as_bytes().get(1) == Some(&b':')
        && matches!(text.as_bytes().get(2), Some(b'/' | b'\\'))
    {
        return false;
    }
    text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// `artist.<image ext>` or `banner.<image ext>`, as the export writes them
/// into an artist's folder.
fn artist_image(path: &Path) -> Option<ArtistImage> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let kind = [ArtistImageKind::Image, ArtistImageKind::Banner]
        .into_iter()
        .find(|kind| kind.stem() == stem)?;
    if !["jpg", "jpeg", "png", "webp", "gif"].contains(&extension.as_str()) {
        return None;
    }
    Some(ArtistImage {
        folder: path.parent()?.file_name()?.to_str()?.to_owned(),
        kind,
        path: path.canonicalize().unwrap_or_else(|_| path.to_owned()),
    })
}

/// Discover audio, playlists and their referenced audio across one or more
/// files and folders in a single deduplicated import plan.
/// A playlist entry is a local file, never another playlist or a URL.
pub fn scan(roots: &[PathBuf]) -> Result<ImportPlan, ImportError> {
    if roots.is_empty() {
        return Ok(ImportPlan::default());
    }
    let single = roots.len() == 1;
    let mut plan = ImportPlan::default();
    let mut sources = BTreeMap::new();
    let mut covers = HashMap::new();
    // By canonical path, as the sources: a playlist entry is counted once.
    let mut unsupported: BTreeMap<PathBuf, &'static str> = BTreeMap::new();
    let mut images: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut paired_images = HashSet::new();
    let mut seen_playlists = HashSet::new();

    for raw_root in roots {
        let root = match raw_root.canonicalize() {
            Ok(root) => root,
            Err(error) if single => return Err(ImportError::Failed(error.to_string())),
            Err(error) => {
                plan.problems.push((raw_root.clone(), error.to_string()));
                continue;
            }
        };
        let listing = match crate::list(&root) {
            Ok(listing) => listing,
            Err(error) if single => return Err(error),
            Err(error) => {
                plan.problems.push((root, error.to_string()));
                continue;
            }
        };
        for (path, format) in listing.unsupported {
            unsupported.insert(path.canonicalize().unwrap_or(path), format);
        }
        for mut source in listing.sources {
            source.path = source.path.canonicalize().unwrap_or(source.path);
            sources.insert(source.path.clone(), source);
        }
        for entry in WalkDir::new(&root).follow_links(true).sort_by_file_name() {
            let Ok(entry) = entry else { continue };
            if !entry.file_type().is_file() {
                continue;
            }
            if !is_playlist(entry.path()) {
                if let Some(image) = artist_image(entry.path()) {
                    plan.artist_images.push(image);
                } else if let Some(name) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.strip_prefix("tag_"))
                    .and_then(|name| name.strip_suffix(".jpg"))
                    .filter(|name| !name.trim().is_empty())
                {
                    let name = name
                        .chars()
                        .take(tape_core::ops::MAX_TAG_NAME_CHARS)
                        .collect();
                    let canonical = entry
                        .path()
                        .canonicalize()
                        .unwrap_or_else(|_| entry.into_path());
                    images.insert(canonical, name);
                }
                continue;
            }
            let canonical_playlist = entry
                .path()
                .canonicalize()
                .unwrap_or_else(|_| entry.path().to_path_buf());
            if !seen_playlists.insert(canonical_playlist) {
                continue;
            }
            let mut playlist = match read_playlist(entry.path()) {
                Ok(playlist) => playlist,
                Err(error) => {
                    plan.problems
                        .push((entry.path().to_owned(), error.to_string()));
                    continue;
                }
            };
            let mut resolved = Vec::new();
            for reference in &playlist.tracks {
                // `None`: a file of a format that cannot be imported, told
                // with the others.
                let result = (|| {
                    if remote_or_uri(reference) {
                        return Err("Only local filesystem paths are supported".to_owned());
                    }
                    if is_playlist(reference) {
                        return Err("Nested playlists are not imported".to_owned());
                    }
                    let path = entry
                        .path()
                        .parent()
                        .unwrap_or(Path::new("."))
                        .join(reference);
                    let path = path.canonicalize().map_err(|e| e.to_string())?;
                    let metadata = path.metadata().map_err(|e| e.to_string())?;
                    if !metadata.is_file() {
                        return Err("Playlist entry is not a file".into());
                    }
                    if let Some(format) = crate::list::unsupported_format(&path) {
                        unsupported.insert(path, format);
                        return Ok(None);
                    }
                    if !sources.contains_key(&path) {
                        let source = crate::list::referenced_source(&path, &metadata, &mut covers);
                        sources.insert(path.clone(), source);
                    }
                    Ok(Some(path))
                })();
                match result {
                    Ok(Some(path)) => resolved.push(path),
                    Ok(None) => {}
                    Err(error) => plan.problems.push((
                        playlist.path.clone(),
                        format!("{}: {error}", reference.display()),
                    )),
                }
            }
            if let Some(image) = &playlist.image {
                if image.is_file() {
                    let canonical = image.canonicalize().unwrap_or_else(|_| image.clone());
                    paired_images.insert(canonical);
                } else {
                    plan.problems.push((
                        image.clone(),
                        "Tag image is missing or is not a file".into(),
                    ));
                    playlist.image = None;
                }
            }
            playlist.tracks = resolved;
            plan.playlists.push(playlist);
        }
    }
    plan.unsupported = unsupported.into_iter().collect();
    plan.tag_images = images
        .into_iter()
        .filter(|(path, _)| !paired_images.contains(path))
        .map(|(path, name)| (name, path))
        .collect();
    // Roots may overlap.
    plan.artist_images.sort_by(|a, b| a.path.cmp(&b.path));
    plan.artist_images.dedup_by(|a, b| a.path == b.path);
    plan.sources = sources.into_values().collect();
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::remote_or_uri;
    use std::path::Path;

    #[test]
    fn drive_paths_are_local_but_urls_and_network_paths_are_not() {
        for path in [r"C:\music\a.mp3", "D:/music/a.mp3", "./Artist/track.flac"] {
            assert!(!remote_or_uri(Path::new(path)), "{path}");
        }
        for path in [
            "https://example.com/a.mp3",
            "file:///music/a.mp3",
            r"\\server\music\a.mp3",
            "//server/a.mp3",
        ] {
            assert!(remote_or_uri(Path::new(path)), "{path}");
        }
    }
}
