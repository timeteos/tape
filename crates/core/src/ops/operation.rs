use super::artists::{InvalidTrackArtists, TrackArtists};
use super::{Position, PositionError};
use std::fmt;

use super::clock::{Clock, Timestamp, Version};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use crate::lyrics::{TimedLyrics, valid_lyrics};
use crate::{AlbumId, ArtistId, DuelOutcome, Loudness};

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
                track
                    .artists
                    .validate()
                    .map_err(InvalidOperation::Artists)?;
                if track.title.is_empty()
                    || [
                        track.album.as_deref(),
                        track.album_artist.as_deref(),
                        track.album_artist_sort_name.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|name| name.trim().is_empty())
                {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
            }
            OperationKind::RecordDuel { left, right, .. } => {
                if left == right {
                    return Err(InvalidOperation::SelfDuel);
                }
            }
            OperationKind::SetTrackField { value, .. } => match value {
                TrackValue::Title(text) if text.is_empty() => {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                TrackValue::Artists(artists) => {
                    artists.validate().map_err(InvalidOperation::Artists)?
                }
                TrackValue::Album(Some(text))
                | TrackValue::AlbumArtist(Some(text))
                | TrackValue::AlbumArtistSortName(Some(text))
                    if text.trim().is_empty() =>
                {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                TrackValue::Loudness(Some(loudness)) if !loudness.is_plausible() => {
                    return Err(InvalidOperation::ImplausibleLoudness(loudness.hundredths()));
                }
                _ => {}
            },
            OperationKind::RegisterTag { name, .. } => validate_tag_name(name)?,
            OperationKind::SetTagField { value, .. } => match value {
                TagValue::Name(name) => validate_tag_name(name)?,
                TagValue::Description(Some(text)) if text.trim().is_empty() => {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
                TagValue::Description(_) | TagValue::Image(_) => {}
            },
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
            OperationKind::DeleteTrack { tracks }
            | OperationKind::RemoveTagFromTrack { tracks, .. } => {
                if tracks.is_empty() || tracks.len() > MAX_TRACKS_PER_OPERATION {
                    return Err(InvalidOperation::BadListCount {
                        what: "tracks",
                        len: tracks.len(),
                        max: MAX_TRACKS_PER_OPERATION,
                    });
                }
                if !tracks.is_sorted_by(|a, b| a < b) {
                    return Err(InvalidOperation::ListNotCanonical("tracks"));
                }
            }
            OperationKind::AddTagToTrack { entries, .. } => {
                if entries.is_empty() || entries.len() > MAX_TAG_ADDS_PER_OPERATION {
                    return Err(InvalidOperation::BadListCount {
                        what: "tag entries",
                        len: entries.len(),
                        max: MAX_TAG_ADDS_PER_OPERATION,
                    });
                }
                if !entries.is_sorted_by(|a, b| a.0 < b.0) {
                    return Err(InvalidOperation::ListNotCanonical("tag entries"));
                }
                for (_, position) in entries {
                    position.validate().map_err(InvalidOperation::Position)?;
                }
            }
            OperationKind::MoveTrackInTag { position, .. } => {
                position.validate().map_err(InvalidOperation::Position)?
            }
            OperationKind::RecordPlayIntent {
                source: PlaySource::Album(AlbumId(id)) | PlaySource::Artist(ArtistId(id)),
            }
            | OperationKind::SetArtistField {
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
            | OperationKind::InitializeDiscoverySecret { .. }
            | OperationKind::RecordPlay { .. }
            | OperationKind::DeleteTag { .. } => {}
            OperationKind::AcquiredFiles { blobs } | OperationKind::ReleasedFiles { blobs } => {
                if blobs.is_empty() || blobs.len() > MAX_FILES_PER_OPERATION {
                    return Err(InvalidOperation::BadListCount {
                        what: "files",
                        len: blobs.len(),
                        max: MAX_FILES_PER_OPERATION,
                    });
                }
                if !blobs.is_sorted_by(|a, b| a < b) {
                    return Err(InvalidOperation::ListNotCanonical("files"));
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
                track.album.as_deref(),
                track.album_artist.as_deref(),
                track.album_artist_sort_name.as_deref(),
            ]
            .into_iter()
            .flatten()
            .chain(artist_texts(&track.artists))
            .collect(),
            OperationKind::SetTrackField {
                value: TrackValue::Title(text),
                ..
            } => vec![text.as_str()],
            OperationKind::SetTrackField {
                value: TrackValue::Artists(artists),
                ..
            } => artist_texts(artists).collect(),
            OperationKind::SetTrackField {
                value:
                    TrackValue::Album(Some(text))
                    | TrackValue::AlbumArtist(Some(text))
                    | TrackValue::AlbumArtistSortName(Some(text)),
                ..
            } => vec![text.as_str()],
            OperationKind::SetTagField {
                value: TagValue::Name(text) | TagValue::Description(Some(text)),
                ..
            } => vec![text.as_str()],
            OperationKind::RegisterTag { name, .. }
            | OperationKind::AddDevice { name, .. }
            | OperationKind::DescribeDevice { name, .. } => vec![name.as_str()],
            _ => Vec::new(),
        };
        texts.into_iter()
    }
}

fn artist_texts(artists: &TrackArtists) -> impl Iterator<Item = &str> {
    artists
        .iter()
        .flat_map(|artist| [Some(artist.name.as_str()), artist.sort_name.as_deref()])
        .flatten()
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

/// Most tracks one `DeleteTrack` or `RemoveTagFromTrack` operation lists.
/// Matches [`MAX_FILES_PER_OPERATION`]: fits well under [`MAX_OP_BYTES`]
/// (12 bytes per track id) and stays under SQLite's 999 bound-parameter limit.
pub const MAX_TRACKS_PER_OPERATION: usize = 900;

/// Most `(track, position)` entries one `AddTagToTrack` operation lists.
/// Derived from [`MAX_OP_BYTES`] (30 KiB): 21-byte header + 12-byte tag id +
/// 2-byte count + `n * (12 + 2 + MAX_POSITION_BYTES)` <= 30,720 gives `n = 29`
/// (30,137 bytes; 30 would be 31,175 bytes).
pub const MAX_TAG_ADDS_PER_OPERATION: usize = 29;

fn validate_tag_name(name: &str) -> Result<(), InvalidOperation> {
    if name.is_empty() {
        return Err(InvalidOperation::EmptyRequiredText);
    }
    let chars = name.chars().count();
    if chars > MAX_TAG_NAME_CHARS {
        return Err(InvalidOperation::TagNameTooLong(chars));
    }
    Ok(())
}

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
    /// The user's preference between two distinct tracks.
    RecordDuel {
        left: TrackId,
        right: TrackId,
        outcome: DuelOutcome,
    },
    /// The user set or emptied one field of a track.
    SetTrackField {
        track: TrackId,
        value: TrackValue,
    },
    /// The user deleted one or more tracks. The list is canonical: not empty,
    /// strictly increasing, at most [`MAX_TRACKS_PER_OPERATION`].
    DeleteTrack {
        tracks: Vec<TrackId>,
    },
    /// A listen of a track, with the whole seconds heard (may be 0 for a
    /// sub-second track).
    RecordPlay {
        track: TrackId,
        seconds: u32,
    },
    /// The user chose to play an album, an artist or a tag.
    RecordPlayIntent {
        source: PlaySource,
    },
    /// The user set or cleared one photo slot of an artist.
    SetArtistField {
        artist: ArtistId,
        value: ArtistValue,
    },
    /// The tag id is this operation's id. Every tag has an image from its
    /// creation.
    RegisterTag {
        name: String,
        image: Cover,
    },
    /// The user set or emptied one field of a tag.
    SetTagField {
        tag: TagId,
        value: TagValue,
    },
    DeleteTag {
        tag: TagId,
    },
    /// The user tagged one or more tracks with `tag`. `entries` is canonical:
    /// not empty, track ids strictly increasing, at most [`MAX_TAG_ADDS_PER_OPERATION`].
    AddTagToTrack {
        tag: TagId,
        entries: Vec<(TrackId, Position)>,
    },
    MoveTrackInTag {
        track: TrackId,
        tag: TagId,
        position: Position,
    },
    /// Cancels the additions of this tag to these tracks that the author had
    /// seen (its basis). `tracks` is canonical: not empty, strictly
    /// increasing, at most [`MAX_TRACKS_PER_OPERATION`].
    RemoveTagFromTrack {
        tag: TagId,
        tracks: Vec<TrackId>,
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

/// A new value for one of an artist's photo slots, each with its own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistValue {
    /// Default artist photo (shown in lists and as fallback in the artist view).
    Image(Option<Cover>),
    /// Optional larger header photo for the artist view.
    Banner(Option<Cover>),
}

/// A new value for one of a tag's editable fields, each with its own version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValue {
    Name(String),
    Description(Option<String>),
    Image(Cover),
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
    /// The track's artists (ADR 0017); empty is the unknown artist.
    pub artists: TrackArtists,
    pub album: Option<String>,
    pub album_artist: Option<String>,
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
    /// The whole artist list, names and sort names, one version (ADR 0017).
    Artists,
    Album,
    AlbumArtist,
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
    pub const ALL: [TrackField; 10] = [
        TrackField::Title,
        TrackField::Artists,
        TrackField::Album,
        TrackField::AlbumArtist,
        TrackField::TrackNumber,
        TrackField::DiscNumber,
        TrackField::Year,
        TrackField::Cover,
        TrackField::AlbumArtistSortName,
        TrackField::Loudness,
    ];
}

/// A new value for one editable field. Optional fields carry `Option` so
/// setting and emptying are the same operation; the title is required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackValue {
    Title(String),
    Artists(TrackArtists),
    Album(Option<String>),
    AlbumArtist(Option<String>),
    AlbumArtistSortName(Option<String>),
    TrackNumber(Option<u32>),
    DiscNumber(Option<u32>),
    Year(Option<u32>),
    Cover(Option<Cover>),
    Loudness(Option<Loudness>),
}

impl TrackValue {
    pub fn field(&self) -> TrackField {
        match self {
            TrackValue::Title(_) => TrackField::Title,
            TrackValue::Artists(_) => TrackField::Artists,
            TrackValue::Album(_) => TrackField::Album,
            TrackValue::AlbumArtist(_) => TrackField::AlbumArtist,
            TrackValue::AlbumArtistSortName(_) => TrackField::AlbumArtistSortName,
            TrackValue::TrackNumber(_) => TrackField::TrackNumber,
            TrackValue::DiscNumber(_) => TrackField::DiscNumber,
            TrackValue::Year(_) => TrackField::Year,
            TrackValue::Cover(_) => TrackField::Cover,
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
            }
        )
    }

    pub fn is_duel(&self) -> bool {
        matches!(self, Self::RecordDuel { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidOperation {
    SelfDuel,
    Position(PositionError),
    Artists(InvalidTrackArtists),
    ZeroSequence,
    /// An `Observed` clock with an entry for its own author.
    ObservedOwnOperations,
    /// An empty or blank text where a value is required (or `Some("")` for an
    /// optional field that should be `None`).
    EmptyRequiredText,
    /// A device key that is not a compressed P-256 point.
    BadDeviceKey,
    DescribeOtherDevice,
    /// A loudness (hundredths of LUFS) outside [`Loudness::is_plausible`].
    ImplausibleLoudness(i16),
    TextTooLong(usize),
    InvalidLyrics,
    InvalidTimedLyrics,
    BrowsingIdTooLong(usize),
    /// A tag name longer than [`MAX_TAG_NAME_CHARS`], with its length.
    TagNameTooLong(usize),
    TooManyDevices(usize),
    /// A list that is empty or longer than its maximum count.
    BadListCount {
        what: &'static str,
        len: usize,
        max: usize,
    },
    /// A list that is not strictly increasing (unsorted or duplicated).
    ListNotCanonical(&'static str),
}

impl fmt::Display for InvalidOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Position(error) => error.fmt(f),
            Self::Artists(error) => error.fmt(f),
            Self::ZeroSequence => f.write_str("sequence numbers start at 1"),
            Self::ObservedOwnOperations => {
                f.write_str("an Observed clock cannot list its author's own operations")
            }
            Self::EmptyRequiredText => f.write_str("text field cannot be empty or whitespace-only"),
            Self::DescribeOtherDevice => f.write_str("a device can only describe itself"),
            Self::BadDeviceKey => f.write_str("not a compressed P-256 public key"),
            Self::SelfDuel => f.write_str("a track cannot duel itself"),
            Self::ImplausibleLoudness(hundredths) => {
                write!(
                    f,
                    "a loudness of {hundredths} hundredths of LUFS is not real audio"
                )
            }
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
            Self::BadListCount { what, len, max } => {
                write!(f, "list of {len} {what} is empty or exceeds {max}")
            }
            Self::ListNotCanonical(what) => {
                write!(f, "{what} list is not sorted or contains a duplicate")
            }
        }
    }
}

impl std::error::Error for InvalidOperation {}
