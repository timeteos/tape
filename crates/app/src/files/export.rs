//! Exporting the library to a folder the user picks: a copy of each track
//! this device has, tagged with the library's current fields, at
//! `Artist/Album/NN Title.ext`, and each tag as an M3U8 playlist of the
//! copies, in the tag's order. The stored files are only read, and no
//! existing file is replaced: a name taken gets a number.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tape_catalog::Track;
use tape_core::{TagQuery, TrackFilter, TrackId, TrackQuery, TrackSort};

use crate::files::importer::{ExportTags, Importer};
use crate::{AppError, AppResult, TapeApp};

/// What an export did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// Tracks copied.
    pub exported: usize,
    /// Playlists written, including tags with no locally available tracks.
    pub playlists: usize,
    /// "Artist – Title" of the tracks whose file is not on this device.
    pub missing: Vec<String>,
    /// "Artist – Title: why" of the tracks that could not be copied.
    pub failed: Vec<String>,
}

/// Work currently being done by the library export.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportPhase {
    #[default]
    Preparing,
    Tracks,
    Playlists,
}

/// Progress advances after each track is copied, skipped, or fails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportProgress {
    pub phase: ExportPhase,
    pub processed: usize,
    pub total: usize,
}

/// A track to copy, with its files on this device.
struct Export {
    track: Track,
    audio: PathBuf,
    cover: Option<PathBuf>,
}

impl TapeApp {
    /// Exports the open library into `folder` (see the module). Slow: it
    /// copies every file; runs on the app's runtime.
    pub async fn export_library(&self, folder: PathBuf) -> AppResult<ExportReport> {
        self.export_library_with_progress(folder, |_| {}).await
    }

    /// Like `export_library`, reporting progress from the app's worker threads.
    pub async fn export_library_with_progress(
        &self,
        folder: PathBuf,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
    ) -> AppResult<ExportReport> {
        let state = self.app_state()?;
        let importer = self
            .inner
            .services
            .importer
            .clone()
            .ok_or(AppError::Unavailable(
                "Exporting is unavailable on this device",
            ))?;
        let files_path = self.inner.config.files_path.clone();
        let export = async move {
            progress(ExportProgress::default());
            if !folder.is_dir() {
                return Err(AppError::Invalid(format!(
                    "{} is not a folder",
                    folder.display()
                )));
            }
            if inside(&folder, &files_path) {
                return Err(AppError::Invalid(
                    "Choose a folder outside the app's own files".into(),
                ));
            }
            let library = &state.library;
            let mut copies = Vec::new();
            let mut missing = Vec::new();
            let tracks = library.catalog.tracks(TrackQuery::new()).await?;
            let mut current = ExportProgress {
                phase: ExportPhase::Tracks,
                processed: 0,
                total: tracks.len(),
            };
            progress(current);
            for track in tracks {
                let Some(audio) = library.files.locate(track.blob_id).await? else {
                    missing.push(label(&track));
                    current.processed += 1;
                    progress(current);
                    continue;
                };
                let cover = match track.cover_art {
                    Some(blob) => library.files.locate(blob).await?,
                    None => None,
                };
                copies.push(Export {
                    track,
                    audio,
                    cover,
                });
            }
            let mut playlists = Vec::new();
            for tag in library.catalog.tags(TagQuery::new()).await? {
                let query = TrackQuery::new()
                    .filter(TrackFilter::has_tag(tag.id))
                    .sort([TrackSort::TagOrder]);
                playlists.push((tag.display_name, library.catalog.track_ids(query).await?));
            }
            tokio::task::spawn_blocking(move || {
                let mut report = write(&*importer, &folder, copies, playlists, current, &progress);
                report.missing = missing;
                report
            })
            .await
            .map_err(|error| AppError::Failed(error.to_string()))
        };
        self.inner
            .runtime
            .spawn(export)
            .await
            .map_err(|error| AppError::Failed(error.to_string()))?
    }
}

/// Whether `path` is `parent` or under it, once both are resolved.
fn inside(path: &Path, parent: &Path) -> bool {
    match (path.canonicalize(), parent.canonicalize()) {
        (Ok(path), Ok(parent)) => path.starts_with(parent),
        _ => false,
    }
}

/// Copies the tracks and writes the playlists (each a tag's name and its
/// tracks in order) into `folder`. Blocking.
fn write(
    importer: &dyn Importer,
    folder: &Path,
    copies: Vec<Export>,
    playlists: Vec<(String, Vec<TrackId>)>,
    mut current: ExportProgress,
    progress: &dyn Fn(ExportProgress),
) -> ExportReport {
    let mut report = ExportReport::default();
    // Each track copied: its path under `folder`, and the track.
    let mut copied: HashMap<TrackId, (PathBuf, Track)> = HashMap::new();
    for Export {
        track,
        audio,
        cover,
    } in copies
    {
        let artist = track.album_artist.as_deref().unwrap_or(&track.artist);
        let relative = Path::new(&safe_name(artist, "Unknown Artist")).join(safe_name(
            track.album.as_deref().unwrap_or(""),
            "Unknown Album",
        ));
        let dir = folder.join(&relative);
        let tags = ExportTags {
            title: track.title.clone(),
            artist: track.artist.clone(),
            artist_sort: track.artist_sort.clone(),
            album_artist_sort: track.album_artist_sort.clone(),
            album: track.album.clone(),
            album_artist: track.album_artist.clone(),
            track_number: track.track_number,
            disc_number: track.disc_number,
            year: track.year,
            cover,
        };
        let result = create_export_dirs(folder, &relative)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                importer
                    .export(&audio, &dir, &file_stem(&track), &tags)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(path) => {
                let name = path.file_name().map(PathBuf::from).unwrap_or_default();
                copied.insert(track.id.clone(), (relative.join(name), track));
                report.exported += 1;
            }
            Err(error) => report.failed.push(format!("{}: {error}", label(&track))),
        }
        current.processed += 1;
        progress(current);
    }
    current.phase = ExportPhase::Playlists;
    progress(current);
    for (name, tracks) in playlists {
        let entries: Vec<_> = tracks.iter().filter_map(|id| copied.get(id)).collect();
        let mut text = format!("#EXTM3U\n#PLAYLIST:{}\n", one_line(&name));
        for (path, track) in entries {
            let seconds = track.duration_seconds.map_or(-1, i64::from);
            let path: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
            text.push_str(&format!(
                "#EXTINF:{seconds},{}\n./{}\n",
                one_line(&label(track)),
                path.join("/")
            ));
        }
        match write_new(folder, &safe_name(&name, "Playlist"), "m3u8", &text) {
            Ok(()) => report.playlists += 1,
            Err(error) => report.failed.push(format!("Playlist {name}: {error}")),
        }
    }
    report
}

/// Create only real directories beneath the selected root. Existing symlinks
/// must not redirect exported audio outside that folder.
fn create_export_dirs(root: &Path, relative: &Path) -> io::Result<()> {
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if !fs::symlink_metadata(&path)?.file_type().is_dir() {
                    return Err(io::Error::other(
                        "Export path contains a symlink or non-directory",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// `NN Title`, `D-NN Title` past the first disc, or `Title` without a
/// track number.
fn file_stem(track: &Track) -> String {
    let title = safe_name(&track.title, "Unknown Title");
    match (
        track.disc_number.filter(|disc| *disc > 1),
        track.track_number,
    ) {
        (Some(disc), Some(number)) => format!("{disc}-{number:02} {title}"),
        (None, Some(number)) => format!("{number:02} {title}"),
        (_, None) => title,
    }
}

fn label(track: &Track) -> String {
    format!("{} – {}", track.artist, track.title)
}

fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// `name` as a file or folder name on any system: no separator, no
/// character Windows refuses, no leading dot, at most 120 bytes; `fallback`
/// when nothing is left.
fn safe_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut short = String::new();
    for c in cleaned
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .chars()
    {
        if short.len() + c.len_utf8() > 120 {
            break;
        }
        short.push(c);
    }
    let short = short.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if short.is_empty() {
        return fallback.to_owned();
    }
    let base = short
        .split('.')
        .next()
        .unwrap_or(short)
        .to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{short}")
    } else {
        short.to_owned()
    }
}

/// Writes a new file `stem.extension` in `dir`, numbered when the name is
/// taken.
fn write_new(dir: &Path, stem: &str, extension: &str, text: &str) -> io::Result<()> {
    for n in 1.. {
        let name = match n {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem} ({n}).{extension}"),
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))
        {
            Ok(mut file) => return file.write_all(text.as_bytes()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[cfg(unix)]
    #[test]
    fn directory_symlinks_cannot_redirect_export() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("Artist")).unwrap();
        assert!(
            super::create_export_dirs(root.path(), std::path::Path::new("Artist/Album")).is_err()
        );
        assert!(!outside.path().join("Album").exists());
    }

    #[test]
    fn safe_name_keeps_names_portable() {
        assert_eq!(safe_name("AC/DC", "x"), "AC_DC");
        assert_eq!(
            safe_name("What?: \"Live\" <1>|*", "x"),
            "What__ _Live_ _1___"
        );
        assert_eq!(safe_name("  ..  ", "Unknown Album"), "Unknown Album");
        assert_eq!(safe_name("..hidden.", "x"), "hidden");
        assert_eq!(safe_name("con", "x"), "_con");
        assert_eq!(safe_name("Com1.live", "x"), "_Com1.live");
        assert_eq!(safe_name("Console", "x"), "Console");
        assert_eq!(safe_name(&"é".repeat(100), "x").len(), 120);
    }
}
