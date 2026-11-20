use super::{Position, PositionError};
use std::fmt;

use super::clock::{Clock, Timestamp, Version};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use crate::{AlbumId, ArtistId};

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
                _ => {}
            },
            OperationKind::ClearTrackField { field, .. } => {
                if !field.is_clearable() {
                    return Err(InvalidOperation::NotClearable(*field));
                }
            }
            OperationKind::RegisterTag { name } | OperationKind::RenameTag { name, .. } => {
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
            OperationKind::RecordPlayIntent {
                source: PlaySource::Album(AlbumId(id)) | PlaySource::Artist(ArtistId(id)),
            } if id.is_empty() => return Err(InvalidOperation::EmptyRequiredText),
            OperationKind::RecordPlayIntent { .. }
            | OperationKind::RemoveDevice { .. }
            | OperationKind::SetTagField { .. }
            | OperationKind::ClearTagField { .. }
            | OperationKind::InitializeDiscoverySecret { .. }
            | OperationKind::DeleteTrack { .. }
            | OperationKind::RecordListen { .. }
            | OperationKind::RecordListeningTime { .. }
            | OperationKind::DeleteTag { .. }
            | OperationKind::RemoveTagFromTrack { .. }
            | OperationKind::AcquiredFile { .. }
            | OperationKind::ReleasedFile { .. } => {}
        }
        Ok(())
    }

    /// Every text the operation carries.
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
            OperationKind::RegisterTag { name }
            | OperationKind::RenameTag { name, .. }
            | OperationKind::AddDevice { name, .. }
            | OperationKind::DescribeDevice { name, .. } => vec![name.as_str()],
            OperationKind::RecordPlayIntent {
                source: PlaySource::Album(AlbumId(id)) | PlaySource::Artist(ArtistId(id)),
            } => vec![id.as_str()],
            _ => Vec::new(),
        };
        texts.into_iter()
    }
}

/// Longest text an operation can carry, in UTF-8 bytes (its length is
/// encoded on 16 bits).
pub const MAX_TEXT_BYTES: usize = u16::MAX as usize;

/// Longest tag name, in characters (Unicode scalar values). The catalog's
/// `tags` table checks it too.
pub const MAX_TAG_NAME_CHARS: usize = 64;

/// Most devices an `Observed` clock can list (its length is encoded on 16
/// bits). Clocks list every device that ever wrote in the library.
pub const MAX_DEVICES: usize = u16::MAX as usize;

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
    /// The user (or the import, for the cover) set one field of a track.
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
    RecordListen {
        track: TrackId,
        count: u32,
    },
    RecordListeningTime {
        track: TrackId,
        seconds: u32,
    },
    /// The user chose to play an album, an artist or a tag.
    RecordPlayIntent {
        source: PlaySource,
    },
    /// The tag id is this operation's id.
    RegisterTag {
        name: String,
    },
    RenameTag {
        tag: TagId,
        name: String,
    },
    SetTagField {
        tag: TagId,
        value: TagValue,
    },
    ClearTagField {
        tag: TagId,
        field: TagField,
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
    /// The author reports having the audio file `blob`.
    AcquiredFile {
        blob: BlobId,
    },
    /// The author no longer has the audio file `blob`.
    ReleasedFile {
        blob: BlobId,
    },
}

/// What a play intent was about. Album and artist ids are browsing ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaySource {
    Album(AlbumId),
    Artist(ArtistId),
    Tag(TagId),
}

/// The optional editable fields of a tag, each with its own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TagField {
    Description,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValue {
    Description(String),
    Image { blob: BlobId, size: u64 },
}

impl TagValue {
    pub fn field(&self) -> TagField {
        match self {
            Self::Description(_) => TagField::Description,
            Self::Image { .. } => TagField::Image,
        }
    }
}

/// The fields of an imported track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTrack {
    pub blob: BlobId,
    pub size: u64,
    pub duration_seconds: Option<u32>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub artist_sort_name: Option<String>,
    pub album_artist_sort_name: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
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
}

impl TrackField {
    pub const ALL: [TrackField; 10] = [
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
        }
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
    TextTooLong(usize),
    /// A tag name longer than [`MAX_TAG_NAME_CHARS`], with its length.
    TagNameTooLong(usize),
    TooManyDevices(usize),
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
            Self::TextTooLong(len) => write!(f, "text of {len} bytes exceeds {MAX_TEXT_BYTES}"),
            Self::TagNameTooLong(len) => write!(
                f,
                "tag name of {len} characters exceeds {MAX_TAG_NAME_CHARS}"
            ),
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
        }
    }
}

impl std::error::Error for InvalidOperation {}
