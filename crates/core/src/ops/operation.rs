use std::fmt;

use super::clock::{Clock, Timestamp, Version};
use super::ids::{BlobId, DeviceId, OpId, TagId, TrackId};

/// One change to a library. See `docs/operations.md` for what each kind does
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
        match &self.kind {
            OperationKind::Observed { clock } => {
                if clock.get(self.id.device) != 0 {
                    return Err(InvalidOperation::ObservedOwnOperations);
                }
            }
            OperationKind::RegisterTrack(track) => {
                if track.title.is_empty() || track.artist.is_empty() {
                    return Err(InvalidOperation::EmptyRequiredText);
                }
            }
            OperationKind::SetTrackField { value, .. } => match value {
                TrackValue::Title(text) | TrackValue::Artist(text) if text.is_empty() => {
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
            }
            OperationKind::SetCoverArt { .. }
            | OperationKind::DeleteTrack { .. }
            | OperationKind::RecordListen { .. }
            | OperationKind::RecordListeningTime { .. }
            | OperationKind::DeleteTag { .. }
            | OperationKind::AddTagToTrack { .. }
            | OperationKind::RemoveTagFromTrack { .. } => {}
        }
        Ok(())
    }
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
    /// The user edited one field of a track.
    SetTrackField {
        track: TrackId,
        value: TrackValue,
    },
    /// The user emptied one field of a track (not title or artist).
    ClearTrackField {
        track: TrackId,
        field: TrackField,
    },
    SetCoverArt {
        track: TrackId,
        blob: BlobId,
        size: u64,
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
    /// The tag id is this operation's id.
    RegisterTag {
        name: String,
    },
    RenameTag {
        tag: TagId,
        name: String,
    },
    DeleteTag {
        tag: TagId,
    },
    AddTagToTrack {
        track: TrackId,
        tag: TagId,
    },
    /// Cancels the additions of this tag to this track that the author had
    /// seen (its basis).
    RemoveTagFromTrack {
        track: TrackId,
        tag: TagId,
    },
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
    TrackNumber,
    DiscNumber,
    Year,
}

impl TrackField {
    pub const ALL: [TrackField; 7] = [
        TrackField::Title,
        TrackField::Artist,
        TrackField::Album,
        TrackField::AlbumArtist,
        TrackField::TrackNumber,
        TrackField::DiscNumber,
        TrackField::Year,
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
    TrackNumber(u32),
    DiscNumber(u32),
    Year(u32),
}

impl TrackValue {
    pub fn field(&self) -> TrackField {
        match self {
            TrackValue::Title(_) => TrackField::Title,
            TrackValue::Artist(_) => TrackField::Artist,
            TrackValue::Album(_) => TrackField::Album,
            TrackValue::AlbumArtist(_) => TrackField::AlbumArtist,
            TrackValue::TrackNumber(_) => TrackField::TrackNumber,
            TrackValue::DiscNumber(_) => TrackField::DiscNumber,
            TrackValue::Year(_) => TrackField::Year,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidOperation {
    ZeroSequence,
    /// An `Observed` clock with an entry for its own author.
    ObservedOwnOperations,
    /// An empty title, artist or tag name.
    EmptyRequiredText,
    NotClearable(TrackField),
}

impl fmt::Display for InvalidOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroSequence => f.write_str("sequence numbers start at 1"),
            Self::ObservedOwnOperations => {
                f.write_str("an Observed clock cannot list its author's own operations")
            }
            Self::EmptyRequiredText => f.write_str("title, artist and tag names cannot be empty"),
            Self::NotClearable(field) => write!(f, "{field:?} cannot be cleared"),
        }
    }
}

impl std::error::Error for InvalidOperation {}
