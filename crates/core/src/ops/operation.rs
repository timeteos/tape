use super::{Position, PositionError};
use std::fmt;

use super::clock::{Clock, Timestamp, Version};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use crate::lyrics::{TimedLyrics, valid_lyrics};
use crate::{AlbumId, ArtistId, Loudness};

/// A device's operating system. These codes are shared by the log and catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DevicePlatform {
    Linux = 1,
    MacOs,
    Windows,
    Android,
    Ios,
}

impl DevicePlatform {
    /// Unsupported targets do not publish a description.
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else if cfg!(target_os = "android") {
            Some(Self::Android)
        } else if cfg!(target_os = "ios") {
            Some(Self::Ios)
        } else {
            None
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Linux),
            2 => Some(Self::MacOs),
            3 => Some(Self::Windows),
            4 => Some(Self::Android),
            5 => Some(Self::Ios),
            _ => None,
        }
    }
}

/// One change to a library. See ADR 0001 for what each kind does
/// to the tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: OpId,
    pub timestamp: Timestamp,
    pub kind: OperationKind,
}

impl Operation {
    pub fn author(&self) -> DeviceId {
        self.id.device
    }

    /// Who wrote last, for last-writer-wins fields.
    pub fn version(&self) -> Version {
        Version {
            timestamp: self.timestamp,
            device: self.id.device,
        }
    }

    /// Checks that do not depend on any other operation.
    pub fn validate(&self) -> Result<(), InvalidOperation> {
        if self.id.sequence == 0 {
            return Err(InvalidOperation::ZeroSequence);
        }
        if let Some(len) = self.texts().map(str::len).find(|len| *len > MAX_TEXT_BYTES) {
            return Err(InvalidOperation::TextTooLong(len));
        }
        match &self.kind {
            OperationKind::Observed { clock } => {
                if clock.get(self.id.device) != 0 {
                    return Err(InvalidOperation::ObservedOwnOperations);
                }
                if clock.len() > MAX_DEVICES {
                    return Err(InvalidOperation::TooManyDevices(clock.len()));
                }
            }
            OperationKind::RegisterTrack(track) => {
                if track
                    .lyrics
                    .as_deref()
                    .is_some_and(|text| !valid_lyrics(text))
                {
                    return Err(InvalidOperation::InvalidLyrics);
                }
                if track
                    .timed_lyrics
                    .as_ref()
                    .is_some_and(|lyrics| !lyrics.is_valid())
                {
                    return Err(InvalidOperation::InvalidTimedLyrics);
                }
                if let Some(loudness) = track.loudness
                    && !loudness.is_plausible()
                {
                    return Err(InvalidOperation::ImplausibleLoudness(loudness.hundredths()));
                }
                if track.title.is_empty()
                    || track.artist.is_empty()
                    || [
                        track.artist_sort_name.as_deref(),
                        track.album_artist_sort_name.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|name| name.trim().is_empty())
                {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
            }
            OperationKind::SetTrackField { value, .. } => match value {
                TrackValue::Title(text) | TrackValue::Artist(text) if text.is_empty() => {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                TrackValue::ArtistSortName(text) | TrackValue::AlbumArtistSortName(text)
                    if text.trim().is_empty() =>
                {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                TrackValue::Loudness(loudness) if !loudness.is_plausible() => {
                    return Err(InvalidOperation::ImplausibleLoudness(loudness.hundredths()));
                }
                _ => {}
            },
            OperationKind::ClearTrackField { field, .. } => {
                if !field.is_clearable() {
                    return Err(InvalidOperation::NotClearable(*field));
                }
            }
            OperationKind::RegisterTag { name, .. } | OperationKind::RenameTag { name, .. } => {
                if name.is_empty() {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                let chars = name.chars().count();
                if chars > MAX_TAG_NAME_CHARS {
                    return Err(InvalidOperation::TagNameTooLong(chars));
                }
            }
            OperationKind::DescribeDevice { device, name, .. } => {
                if *device != self.author() {
                    return Err(InvalidOperation::DescribeOtherDevice);
                }
                if name.is_empty() {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
            }
            OperationKind::AddDevice { key, name, .. } => {
                if !key.is_well_formed() {
                    return Err(InvalidOperation::BadDeviceKey);
                }
                if name.is_empty() {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
            }
            OperationKind::AddTagToTrack { position, .. }
            | OperationKind::MoveTrackInTag { position, .. } => {
                position.validate().map_err(InvalidOperation::Position)?
            }
            OperationKind::RecordPlay {
                listens: 0,
                seconds: 0,
                ..
            } => return Err(InvalidOperation::EmptyPlay),
            OperationKind::RecordPlayIntent {
                source: PlaySource::Album(AlbumId(id)) | PlaySource::Artist(ArtistId(id)),
            }
            | OperationKind::SetArtistImage {
                artist: ArtistId(id),
                ..
            }
            | OperationKind::SetArtistBanner {
                artist: ArtistId(id),
                ..
            } => {
                if id.is_empty() {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                if id.len() > MAX_BROWSING_ID_BYTES {
                    return Err(InvalidOperation::BrowsingIdTooLong(id.len()));
                }
            }
            OperationKind::RecordPlayIntent { .. }
            | OperationKind::RemoveDevice { .. }
            | OperationKind::SetTagField { .. }
            | OperationKind::ClearTagDescription { .. }
            | OperationKind::InitializeDiscoverySecret { .. }
            | OperationKind::DeleteTrack { .. }
            | OperationKind::RecordPlay { .. }
            | OperationKind::DeleteTag { .. }
            | OperationKind::RemoveTagFromTrack { .. } => {}
            OperationKind::AcquiredFiles { blobs } | OperationKind::ReleasedFiles { blobs } => {
                if blobs.is_empty() || blobs.len() > MAX_FILES_PER_OPERATION {
                    return Err(InvalidOperation::BadFileCount(blobs.len()));
                }
                if !blobs.is_sorted_by(|a, b| a < b) {
                    return Err(InvalidOperation::FilesNotCanonical);
                }
            }
        }
        Ok(())
    }

    /// Every ordinary text field. Browsing ids have their own
    /// [`MAX_BROWSING_ID_BYTES`] limit.
    fn texts(&self) -> impl Iterator<Item = &str> {
        let texts: Vec<&str> = match &self.kind {
            OperationKind::RegisterTrack(track) => [
                Some(track.title.as_str()),
                Some(track.artist.as_str()),
                track.album.as_deref(),
                track.album_artist.as_deref(),
                track.artist_sort_name.as_deref(),
                track.album_artist_sort_name.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect(),
            OperationKind::SetTrackField {
                value:
                    TrackValue::Title(text)
                    | TrackValue::Artist(text)
                    | TrackValue::Album(text)
                    | TrackValue::AlbumArtist(text)
                    | TrackValue::ArtistSortName(text)
                    | TrackValue::AlbumArtistSortName(text),
                ..
            } => vec![text.as_str()],
            OperationKind::SetTagField {
                value: TagValue::Description(text),
                ..
            } => vec![text.as_str()],
            OperationKind::RegisterTag { name, .. }
            | OperationKind::RenameTag { name, .. }
            | OperationKind::AddDevice { name, .. }
            | OperationKind::DescribeDevice { name, .. } => vec![name.as_str()],
            _ => Vec::new(),
        };
        texts.into_iter()
    }
}

/// Longest ordinary text field an operation can carry, in UTF-8 bytes
/// (track metadata, tag descriptions, device names).
pub const MAX_TEXT_BYTES: usize = 2_048;

/// Longest derived album or artist browsing id carried by an operation,
/// in UTF-8 bytes. Holds `credit || NUL || album` as well as hex-encoded
/// virtual ids (`unknown-album:` / `unknown-artist-album:`).
pub const MAX_BROWSING_ID_BYTES: usize = 2 * MAX_TEXT_BYTES + 128;

/// Longest tag name, in characters (Unicode scalar values). The catalog's
/// `tags` table checks it too.
pub const MAX_TAG_NAME_CHARS: usize = 64;

/// Most distinct author devices a library clock (`Observed`, `Hello`, `Pull`,
/// `Push`) can list over the lifetime of a library.
pub const MAX_DEVICES: usize = 1_024;

/// Maximum wire-encoded byte size of any single valid operation, including
/// its 21-byte header. Guaranteed by the per-field caps above and checked at
/// compile time by `wire::max_payload_bytes`.
pub const MAX_OP_BYTES: usize = 30 * 1024;

/// Most audio files one `AcquiredFiles` or `ReleasedFiles` operation lists.
/// 900 ids of 32 bytes plus the header fit under [`MAX_OP_BYTES`] with room,
/// and stay under SQLite's classic 999 bound-parameter limit, so the
/// projection can bind one placeholder per blob.
pub const MAX_FILES_PER_OPERATION: usize = 900;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationKind {
    /// What the author knew of other devices when it resumed writing after a
    /// sync. Written automatically, never by the user. Its clock has no entry
    /// for the author itself.
    Observed {
        clock: Clock,
    },
    /// A track was imported. The track id is this operation's id.
    RegisterTrack(NewTrack),
    /// The user set one field of a track.
    SetTrackField {
        track: TrackId,
        value: TrackValue,
    },
    /// The user emptied one field of a track (not title or artist).
    ClearTrackField {
        track: TrackId,
        field: TrackField,
    },
    DeleteTrack {
        track: TrackId,
    },
    /// A play delta: listen count (usually 0 or 1) and/or heard seconds.
    /// At least one of `listens` and `seconds` must be non-zero.
    RecordPlay {
        track: TrackId,
        listens: u32,
        seconds: u32,
    },
    /// The user chose to play an album, an artist or a tag.
    RecordPlayIntent {
        source: PlaySource,
    },
    /// Default artist photo (shown in lists and as fallback in the artist view).
    SetArtistImage {
        artist: ArtistId,
        image: Option<Cover>,
    },
    /// Optional larger header photo for the artist view.
    SetArtistBanner {
        artist: ArtistId,
        image: Option<Cover>,
    },
    /// The tag id is this operation's id. Every tag has an image from its
    /// creation.
    RegisterTag {
        name: String,
        image: Cover,
    },
    RenameTag {
        tag: TagId,
        name: String,
    },
    SetTagField {
        tag: TagId,
        value: TagValue,
    },
    ClearTagDescription {
        tag: TagId,
    },
    DeleteTag {
        tag: TagId,
    },
    AddTagToTrack {
        track: TrackId,
        tag: TagId,
        position: Position,
    },
    MoveTrackInTag {
        track: TrackId,
        tag: TagId,
        position: Position,
    },
    /// Cancels the additions of this tag to this track that the author had
    /// seen (its basis).
    RemoveTagFromTrack {
        track: TrackId,
        tag: TagId,
    },
    /// A device joined the library under `device`: its key may sync it
    /// from now on.
    AddDevice {
        device: DeviceId,
        key: DeviceKey,
        name: String,
    },
    DescribeDevice {
        device: DeviceId,
        name: String,
        platform: DevicePlatform,
    },
    /// This membership ends, for good: the device id is never a member
    /// again. The device itself may be paired again, under a new id.
    RemoveDevice {
        device: DeviceId,
    },
    /// The lifetime library credential, drawn at creation and copied at pairing.
    /// Lowest version wins; every legitimate initialization has the same secret.
    InitializeDiscoverySecret {
        secret: DiscoverySecret,
    },
    /// The author reports having these audio files. The list is canonical:
    /// not empty, strictly increasing, at most [`MAX_FILES_PER_OPERATION`].
    AcquiredFiles {
        blobs: Vec<BlobId>,
    },
    /// The author no longer has these audio files (same list rules).
    ReleasedFiles {
        blobs: Vec<BlobId>,
    },
}

/// What a play intent was about. Album and artist ids are browsing ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaySource {
    Album(AlbumId),
    Artist(ArtistId),
    Tag(TagId),
}

/// A new value for one of a tag's editable fields, each with its own version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValue {
    Description(String),
    Image { blob: BlobId, size: u64 },
}

/// Artwork stored in the library: its image blob and byte size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cover {
    pub blob: BlobId,
    pub size: u64,
}

/// The fields of an imported track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTrack {
    pub blob: BlobId,
    pub size: u64,
    pub duration_seconds: u32,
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
    pub timed_lyrics: Option<TimedLyrics>,
    pub cover: Option<Cover>,
    /// What the file's ReplayGain track gain tag says (ADR 0007). A track
    /// without one is measured later, by a device that can decode it.
    pub loudness: Option<Loudness>,
}

/// The editable fields of a track, each with its own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrackField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    ArtistSortName,
    AlbumArtistSortName,
    TrackNumber,
    DiscNumber,
    Year,
    /// The cover art: an image blob and its size, one version for both.
    Cover,
    /// The integrated loudness, measured by the app, never edited by a user
    /// (ADR 0007). Set: the loudness. Cleared: measured, and there is none.
    Loudness,
}

impl TrackField {
    pub const ALL: [TrackField; 11] = [
        TrackField::Title,
        TrackField::Artist,
        TrackField::Album,
        TrackField::AlbumArtist,
        TrackField::TrackNumber,
        TrackField::DiscNumber,
        TrackField::Year,
        TrackField::Cover,
        TrackField::ArtistSortName,
        TrackField::AlbumArtistSortName,
        TrackField::Loudness,
    ];

    /// Title and artist cannot be empty.
    pub fn is_clearable(self) -> bool {
        !matches!(self, TrackField::Title | TrackField::Artist)
    }
}

/// A new value for one editable field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackValue {
    Title(String),
    Artist(String),
    Album(String),
    AlbumArtist(String),
    ArtistSortName(String),
    AlbumArtistSortName(String),
    TrackNumber(u32),
    DiscNumber(u32),
    Year(u32),
    Cover { blob: BlobId, size: u64 },
    Loudness(Loudness),
}

impl TrackValue {
    pub fn field(&self) -> TrackField {
        match self {
            TrackValue::Title(_) => TrackField::Title,
            TrackValue::Artist(_) => TrackField::Artist,
            TrackValue::Album(_) => TrackField::Album,
            TrackValue::AlbumArtist(_) => TrackField::AlbumArtist,
            TrackValue::ArtistSortName(_) => TrackField::ArtistSortName,
            TrackValue::AlbumArtistSortName(_) => TrackField::AlbumArtistSortName,
            TrackValue::TrackNumber(_) => TrackField::TrackNumber,
            TrackValue::DiscNumber(_) => TrackField::DiscNumber,
            TrackValue::Year(_) => TrackField::Year,
            TrackValue::Cover { .. } => TrackField::Cover,
            TrackValue::Loudness(_) => TrackField::Loudness,
        }
    }
}

impl OperationKind {
    /// A set or clear of a track's loudness: the app's measure, which changes
    /// nothing a view shows, so nothing is refreshed for it.
    pub fn is_loudness(&self) -> bool {
        matches!(
            self,
            OperationKind::SetTrackField {
                value: TrackValue::Loudness(_),
                ..
            } | OperationKind::ClearTrackField {
                field: TrackField::Loudness,
                ..
            }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidOperation {
    Position(PositionError),
    ZeroSequence,
    /// An `Observed` clock with an entry for its own author.
    ObservedOwnOperations,
    /// An empty title, artist, tag name or device name.
    EmptyRequiredText,
    /// A device key that is not a compressed P-256 point.
    BadDeviceKey,
    DescribeOtherDevice,
    NotClearable(TrackField),
    /// A loudness (hundredths of LUFS) outside [`Loudness::is_plausible`].
    ImplausibleLoudness(i16),
    EmptyPlay,
    TextTooLong(usize),
    InvalidLyrics,
    InvalidTimedLyrics,
    BrowsingIdTooLong(usize),
    /// A tag name longer than [`MAX_TAG_NAME_CHARS`], with its length.
    TagNameTooLong(usize),
    TooManyDevices(usize),
    /// A file list that is empty or longer than [`MAX_FILES_PER_OPERATION`].
    BadFileCount(usize),
    /// A file list that is not strictly increasing (unsorted or duplicated).
    FilesNotCanonical,
}

impl fmt::Display for InvalidOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Position(error) => error.fmt(f),
            Self::ZeroSequence => f.write_str("sequence numbers start at 1"),
            Self::ObservedOwnOperations => {
                f.write_str("an Observed clock cannot list its author's own operations")
            }
            Self::EmptyRequiredText => {
                f.write_str("title, artist, sort, tag and device names cannot be empty")
            }
            Self::DescribeOtherDevice => f.write_str("a device can only describe itself"),
            Self::BadDeviceKey => f.write_str("not a compressed P-256 public key"),
            Self::NotClearable(field) => write!(f, "{field:?} cannot be cleared"),
            Self::ImplausibleLoudness(hundredths) => {
                write!(
                    f,
                    "a loudness of {hundredths} hundredths of LUFS is not real audio"
                )
            }
            Self::EmptyPlay => f.write_str("a play must record a listen or listening seconds"),
            Self::TextTooLong(len) => write!(f, "text of {len} bytes exceeds {MAX_TEXT_BYTES}"),
            Self::InvalidLyrics => {
                f.write_str("plain lyrics are empty, contain NUL or exceed the byte limit")
            }
            Self::InvalidTimedLyrics => {
                f.write_str("timed lyrics have no cues, contain NUL or exceed the byte limit")
            }
            Self::BrowsingIdTooLong(len) => write!(
                f,
                "browsing id of {len} bytes exceeds {MAX_BROWSING_ID_BYTES}"
            ),
            Self::TagNameTooLong(len) => write!(
                f,
                "tag name of {len} characters exceeds {MAX_TAG_NAME_CHARS}"
            ),
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
            Self::BadFileCount(len) => write!(
                f,
                "list of {len} files is empty or exceeds {MAX_FILES_PER_OPERATION}"
            ),
            Self::FilesNotCanonical => {
                f.write_str("file list is not sorted or contains a duplicate")
            }
        }
    }
}

impl std::error::Error for InvalidOperation {}
