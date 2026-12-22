//! What an importer hands the app (ADR 0006): a user's file turned into a
//! normalized copy, its cover, and the fields of its track.
//!
//! The types live here so that the importer (`tape-import-export`) produces them
//! without depending on the app, which consumes them.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Loudness;
use crate::ops::{BlobId, NewTrack};

/// A file found under the folder being imported, not opened yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    /// An image file in the same folder (`cover.jpg`, `folder.png`...),
    /// the cover when the file has none of its own.
    pub folder_cover: Option<PathBuf>,
}

/// A local playlist to turn into a catalog tag after its audio is imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub path: PathBuf,
    pub name: String,
    /// Paths in playlist order; canonical local audio paths after scanning.
    pub tracks: Vec<PathBuf>,
    pub description: Option<String>,
    /// Artwork referenced by or discovered alongside the playlist.
    pub image: Option<PathBuf>,
}

/// Files and playlists discovered in one import. Problems do not stop other files.
#[derive(Debug, Clone, Default)]
pub struct ImportPlan {
    pub sources: Vec<Source>,
    /// Audio files of a format that cannot be imported, told by their
    /// extension, with the format's name ("Opus").
    pub unsupported: Vec<(PathBuf, &'static str)>,
    pub playlists: Vec<Playlist>,
    /// Tag names and paths of standalone tag images.
    pub tag_images: Vec<(String, PathBuf)>,
    /// `artist.<ext>` and `banner.<ext>` files, by their artist's folder.
    pub artist_images: Vec<ArtistImage>,
    pub problems: Vec<(PathBuf, String)>,
}

/// Which photo of an artist an exported file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistImageKind {
    /// `artist.<ext>`: the default photo.
    Image,
    /// `banner.<ext>`: the header photo.
    Banner,
}

impl ArtistImageKind {
    /// The file name without its extension.
    pub fn stem(self) -> &'static str {
        match self {
            Self::Image => "artist",
            Self::Banner => "banner",
        }
    }
}

/// An artist photo found in the folder named after the artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistImage {
    /// The name of the folder holding the file: [`file_name`] of the artist's name.
    pub folder: String,
    pub kind: ArtistImageKind,
    pub path: PathBuf,
}

/// `name` as a file or folder name on any system: no separator, no
/// character Windows refuses, no leading dot, at most 120 bytes; `fallback`
/// when nothing is left. The export names folders with it, and the import
/// finds an artist by it.
pub fn file_name(name: &str, fallback: &str) -> String {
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

impl ImportPlan {
    pub fn tag_image_count(&self) -> usize {
        self.tag_images.len()
            + self
                .playlists
                .iter()
                .filter(|playlist| playlist.image.is_some())
                .count()
    }
}

/// A source made ready: its copy and its cover are written, not placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The fields of `RegisterTrack`, read from the tags (the loudness too,
    /// if a ReplayGain tag gives it). `track.blob` and `track.size` are
    /// `audio`'s.
    pub track: NewTrack,
    pub audio: PreparedFile,
    pub cover: Option<PreparedFile>,
}

/// A file written by the importer, in the folder it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedFile {
    /// Where it was written: the app moves it into place or deletes it.
    pub path: PathBuf,
    /// The BLAKE3 hash of the bytes at `path`.
    pub blob: BlobId,
    pub size: u64,
    /// "flac", "mp3", "m4a", "wav"; "jpg", "png", "gif",
    /// "webp" for a cover.
    pub extension: &'static str,
}

/// Why a file was not imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// Not a format the importer can make a copy of (ADR 0006, section 1).
    Unsupported(String),
    /// A file it should handle, but could not: unreadable, damaged, a disk
    /// error.
    Failed(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(message) => write!(f, "not supported: {message}"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ImportError {}

/// Technical properties read from the audio file on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProperties {
    /// "FLAC", "MP3", "AAC", "ALAC", "PCM": what the audio is encoded with, not
    /// the container it is in.
    pub codec: Option<&'static str>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
}

/// What an exported copy's tags say: the library's current fields of its
/// track, and its cover's file on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportTags {
    pub title: String,
    pub artists: crate::ops::TrackArtists,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_artist_sort_name: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub lyrics: Option<String>,
    pub timed_lyrics: Option<crate::lyrics::TimedLyrics>,
    pub cover: Option<PathBuf>,
    /// Written as a ReplayGain track gain, which an import reads back.
    pub loudness: Option<Loudness>,
}

/// How exported tracks and playlists are organized inside the destination folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportLayout {
    /// `<folder>/<Artist>/<Album>/<NN Title>.<ext>`, plus root playlists and tag images,
    /// and `artist.<ext>` / `banner.<ext>` photos in each artist's folder.
    #[default]
    Structured,
    /// `<folder>/<NN Title>.<ext>` directly inside the destination folder.
    Flat,
    /// `<folder>/<Album>/<NN Title>.<ext>` (disambiguated with artist on name collision).
    Albums,
    /// `<folder>/<TagName>/` containing `<Artist>/<Album>/<NN Title>.<ext>`,
    /// `<TagName>.m3u8`, and `tag_<TagName>.jpg`.
    TagFolder,
}

/// What an export did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// Tracks copied.
    pub exported: usize,
    /// Playlists written, including tags with no locally available tracks.
    pub playlists: usize,
    /// Tag artwork files written alongside playlists.
    pub tag_images: usize,
    /// Artist photos written into artist folders.
    pub artist_images: usize,
    /// Top-level files or folders created inside the destination folder, paired
    /// with whether each path is a directory.
    pub items: Vec<(PathBuf, bool)>,
    /// "Artist – Title" of the tracks whose file is not on this device.
    pub missing: Vec<String>,
    /// Tracks, playlists and tag images that could not be written, with reasons.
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

/// A catalog track and the local files needed to export it.
#[derive(Debug, Clone)]
pub struct ExportTrack {
    pub id: crate::TrackId,
    pub audio: Option<PathBuf>,
    pub tags: ExportTags,
    pub duration_seconds: u32,
}

/// An artist's name and the local files of its photos.
#[derive(Debug, Clone)]
pub struct ExportArtist {
    pub name: String,
    pub image: Option<PathBuf>,
    pub banner: Option<PathBuf>,
}

/// A tag's display name and ordered track identifiers.
#[derive(Debug, Clone)]
pub struct ExportPlaylist {
    pub name: String,
    pub tracks: Vec<crate::TrackId>,
    pub description: Option<String>,
    pub image: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn file_name_keeps_names_portable() {
        assert_eq!(file_name("AC/DC", "x"), "AC_DC");
        assert_eq!(
            file_name("What?: \"Live\" <1>|*", "x"),
            "What__ _Live_ _1___"
        );
        assert_eq!(file_name("  ..  ", "Unknown Album"), "Unknown Album");
        assert_eq!(file_name("..hidden.", "x"), "hidden");
        assert_eq!(file_name("con", "x"), "_con");
        assert_eq!(file_name("Com1.live", "x"), "_Com1.live");
        assert_eq!(file_name("Console", "x"), "Console");
        assert_eq!(file_name(&"é".repeat(100), "x").len(), 120);
    }
}

/// Turns a user's file into a normalized copy and the fields of its track.
/// Touches no database and no network.
///
/// Both calls are slow (disk, CPU) and blocking: the app makes them on
/// threads of its own, one file per `prepare`.
pub trait Importer: Send + Sync {
    /// Find audio and local playlists across one or more paths.
    fn scan(&self, roots: &[PathBuf]) -> Result<ImportPlan, ImportError>;

    /// Read technical audio properties. Called on a blocking worker.
    fn audio_properties(&self, _path: &Path) -> Option<AudioProperties> {
        None
    }

    /// Export a catalog snapshot into a folder. Blocking; never replaces files.
    fn export(
        &self,
        folder: &Path,
        tracks: Vec<ExportTrack>,
        playlists: Vec<ExportPlaylist>,
        artists: Vec<ExportArtist>,
        layout: ExportLayout,
        progress: &dyn Fn(ExportProgress),
    ) -> Result<ExportReport, ImportError>;

    /// Copy one audio file to `folder/stem.ext`, `ext` told by its content,
    /// and write `tags` into the copy. Blocking; never replaces a file.
    fn export_track(
        &self,
        audio: &Path,
        folder: &Path,
        stem: &str,
        tags: &ExportTags,
    ) -> Result<PathBuf, ImportError>;

    /// Reads `source` without changing it, and writes its normalized copy,
    /// and its cover if any, into `scratch`.
    fn prepare(&self, source: &Source, scratch: &Path) -> Result<Prepared, ImportError>;

    /// The loudness of the audio file at `path`: `Ok(None)` if it has none
    /// (not decodable, silent), `Err` if the file could not be read (no
    /// verdict). Blocking, and slow: a whole decode.
    fn measure_loudness(&self, path: &Path) -> std::io::Result<Option<Loudness>>;

    /// How loud the audio file at `path` is along its length: `bars` values
    /// from its start to its end, 255 for its loudest. `Ok(None)` if it
    /// cannot be decoded, `Err` if the file could not be read. Blocking, and
    /// slow: a whole decode.
    fn waveform(&self, path: &Path, bars: usize) -> std::io::Result<Option<Vec<u8>>>;
}
