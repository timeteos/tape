//! What an importer hands the app (ADR 0006): a user's file turned into a
//! normalized copy, its cover, and the fields of its track.
//!
//! The types live here so that the importer (`tape-import-export`) produces them
//! without depending on the app, which owns the trait.

use std::fmt;
use std::path::PathBuf;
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
    pub problems: Vec<(PathBuf, String)>,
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
    pub file_type: String,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
}

/// What an exported copy's tags say: the library's current fields of its
/// track, and its cover's file on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportTags {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub artist_sort_name: Option<String>,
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
    /// `<folder>/<Artist>/<Album>/<NN Title>.<ext>`, plus root playlists and tag images.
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

/// A tag's display name and ordered track identifiers.
#[derive(Debug, Clone)]
pub struct ExportPlaylist {
    pub name: String,
    pub tracks: Vec<crate::TrackId>,
    pub description: Option<String>,
    pub image: Option<PathBuf>,
}
