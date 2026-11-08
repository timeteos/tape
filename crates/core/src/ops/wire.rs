//! Binary encoding of operations: little-endian, fixed-size fields, text as a
//! `u16` length followed by UTF-8.
//!
//! ```text
//! header   device u64 | sequence u32 | timestamp u64 | kind u8     21 bytes
//! ids      track / tag id = device u64 | sequence u32               12 bytes
//!          blob id = 32 bytes
//! option   u8 (0 = none, 1 = some) followed by the value
//! clock    u16 entry count, then (device u64 | sequence u32) per entry,
//!          devices in increasing order, sequences > 0
//! ```
//!
//! [`Encoder`] and [`Decoder`] are public so that protocol crates can frame
//! their messages the same way.

use std::fmt;

use super::clock::{Clock, Timestamp};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use super::operation::{NewTrack, Operation, OperationKind, TrackField, TrackValue};

/// Size of the fields every operation starts with.
pub const HEADER_SIZE: usize = 21;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    TextTooLong(usize),
    TooManyDevices(usize),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TextTooLong(len) => write!(f, "text of {len} bytes exceeds {}", u16::MAX),
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {}", u16::MAX),
        }
    }
}

impl std::error::Error for EncodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    UnknownTag {
        what: &'static str,
        tag: u8,
    },
    InvalidText,
    TrailingBytes(usize),
    /// A clock whose devices are not strictly increasing or that has a zero
    /// sequence: a value `encode` never produces.
    NonCanonicalClock,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("input ends in the middle of a value"),
            Self::UnknownTag { what, tag } => write!(f, "unknown {what} {tag}"),
            Self::InvalidText => f.write_str("text is not valid UTF-8"),
            Self::TrailingBytes(count) => write!(f, "{count} unexpected bytes after the value"),
            Self::NonCanonicalClock => {
                f.write_str("clock entries are not in increasing order or have a zero sequence")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

/// Encode one operation.
pub fn encode(operation: &Operation) -> Result<Vec<u8>, EncodeError> {
    let mut encoder = Encoder::default();
    encoder.operation(operation)?;
    Ok(encoder.finish())
}

/// Decode one operation, which must span all of `bytes`.
pub fn decode(bytes: &[u8]) -> Result<Operation, DecodeError> {
    let mut decoder = Decoder::new(bytes);
    let operation = decoder.operation()?;
    decoder.finish()?;
    Ok(operation)
}

mod kind {
    pub const OBSERVED: u8 = 0;
    pub const REGISTER_TRACK: u8 = 1;
    pub const SET_TRACK_FIELD: u8 = 2;
    pub const CLEAR_TRACK_FIELD: u8 = 3;
    pub const DELETE_TRACK: u8 = 4;
    pub const RECORD_LISTEN: u8 = 5;
    pub const RECORD_LISTENING_TIME: u8 = 6;
    pub const REGISTER_TAG: u8 = 7;
    pub const RENAME_TAG: u8 = 8;
    pub const DELETE_TAG: u8 = 9;
    pub const ADD_TAG_TO_TRACK: u8 = 10;
    pub const REMOVE_TAG_FROM_TRACK: u8 = 11;
    pub const ADD_DEVICE: u8 = 12;
    pub const RENAME_DEVICE: u8 = 13;
    pub const REMOVE_DEVICE: u8 = 14;
    pub const SET_DISCOVERY_SECRET: u8 = 15;
    pub const ACQUIRED_FILE: u8 = 16;
    pub const RELEASED_FILE: u8 = 17;
}

/// The byte that identifies an operation's kind in its encoding (the last
/// byte of the header). Storage can index it.
pub fn kind_code(kind: &OperationKind) -> u8 {
    match kind {
        OperationKind::Observed { .. } => kind::OBSERVED,
        OperationKind::RegisterTrack(_) => kind::REGISTER_TRACK,
        OperationKind::SetTrackField { .. } => kind::SET_TRACK_FIELD,
        OperationKind::ClearTrackField { .. } => kind::CLEAR_TRACK_FIELD,
        OperationKind::DeleteTrack { .. } => kind::DELETE_TRACK,
        OperationKind::RecordListen { .. } => kind::RECORD_LISTEN,
        OperationKind::RecordListeningTime { .. } => kind::RECORD_LISTENING_TIME,
        OperationKind::RegisterTag { .. } => kind::REGISTER_TAG,
        OperationKind::RenameTag { .. } => kind::RENAME_TAG,
        OperationKind::DeleteTag { .. } => kind::DELETE_TAG,
        OperationKind::AddTagToTrack { .. } => kind::ADD_TAG_TO_TRACK,
        OperationKind::RemoveTagFromTrack { .. } => kind::REMOVE_TAG_FROM_TRACK,
        OperationKind::AddDevice { .. } => kind::ADD_DEVICE,
        OperationKind::RenameDevice { .. } => kind::RENAME_DEVICE,
        OperationKind::RemoveDevice { .. } => kind::REMOVE_DEVICE,
        OperationKind::SetDiscoverySecret { .. } => kind::SET_DISCOVERY_SECRET,
        OperationKind::AcquiredFile { .. } => kind::ACQUIRED_FILE,
        OperationKind::ReleasedFile { .. } => kind::RELEASED_FILE,
    }
}

/// [`kind_code`] of `Observed`.
pub const OBSERVED_KIND: u8 = kind::OBSERVED;

fn field_tag(field: TrackField) -> u8 {
    match field {
        TrackField::Title => 0,
        TrackField::Artist => 1,
        TrackField::Album => 2,
        TrackField::AlbumArtist => 3,
        TrackField::TrackNumber => 4,
        TrackField::DiscNumber => 5,
        TrackField::Year => 6,
        TrackField::Cover => 7,
    }
}

fn field_from_tag(tag: u8) -> Result<TrackField, DecodeError> {
    TrackField::ALL
        .into_iter()
        .find(|field| field_tag(*field) == tag)
        .ok_or(DecodeError::UnknownTag {
            what: "track field",
            tag,
        })
}

#[derive(Debug, Default)]
pub struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }

    pub fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub fn text(&mut self, text: &str) -> Result<(), EncodeError> {
        let len = u16::try_from(text.len()).map_err(|_| EncodeError::TextTooLong(text.len()))?;
        self.bytes.extend_from_slice(&len.to_le_bytes());
        self.bytes.extend_from_slice(text.as_bytes());
        Ok(())
    }

    /// Raw bytes with a `u32` length.
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.u32(bytes.len() as u32);
        self.bytes.extend_from_slice(bytes);
    }

    pub fn op_id(&mut self, id: OpId) {
        self.u64(id.device.0);
        self.u32(id.sequence);
    }

    pub fn clock(&mut self, clock: &Clock) -> Result<(), EncodeError> {
        let len =
            u16::try_from(clock.len()).map_err(|_| EncodeError::TooManyDevices(clock.len()))?;
        self.bytes.extend_from_slice(&len.to_le_bytes());
        for (device, sequence) in clock.iter() {
            self.op_id(OpId::new(device, sequence));
        }
        Ok(())
    }

    fn option_u32(&mut self, value: Option<u32>) {
        match value {
            None => self.u8(0),
            Some(value) => {
                self.u8(1);
                self.u32(value);
            }
        }
    }

    fn option_text(&mut self, value: Option<&str>) -> Result<(), EncodeError> {
        match value {
            None => self.u8(0),
            Some(text) => {
                self.u8(1);
                self.text(text)?;
            }
        }
        Ok(())
    }

    pub fn operation(&mut self, operation: &Operation) -> Result<(), EncodeError> {
        self.op_id(operation.id);
        self.u64(operation.timestamp.0);
        match &operation.kind {
            OperationKind::Observed { clock } => {
                self.u8(kind::OBSERVED);
                self.clock(clock)?;
            }
            OperationKind::RegisterTrack(track) => {
                self.u8(kind::REGISTER_TRACK);
                self.bytes.extend_from_slice(&track.blob.0);
                self.u64(track.size);
                self.option_u32(track.duration_seconds);
                self.option_u32(track.track_number);
                self.option_u32(track.disc_number);
                self.option_u32(track.year);
                self.text(&track.title)?;
                self.text(&track.artist)?;
                self.option_text(track.album.as_deref())?;
                self.option_text(track.album_artist.as_deref())?;
            }
            OperationKind::SetTrackField { track, value } => {
                self.u8(kind::SET_TRACK_FIELD);
                self.op_id(track.0);
                self.u8(field_tag(value.field()));
                match value {
                    TrackValue::Title(text)
                    | TrackValue::Artist(text)
                    | TrackValue::Album(text)
                    | TrackValue::AlbumArtist(text) => self.text(text)?,
                    TrackValue::TrackNumber(number)
                    | TrackValue::DiscNumber(number)
                    | TrackValue::Year(number) => self.u32(*number),
                    TrackValue::Cover { blob, size } => {
                        self.bytes.extend_from_slice(&blob.0);
                        self.u64(*size);
                    }
                }
            }
            OperationKind::ClearTrackField { track, field } => {
                self.u8(kind::CLEAR_TRACK_FIELD);
                self.op_id(track.0);
                self.u8(field_tag(*field));
            }
            OperationKind::DeleteTrack { track } => {
                self.u8(kind::DELETE_TRACK);
                self.op_id(track.0);
            }
            OperationKind::RecordListen { track, count } => {
                self.u8(kind::RECORD_LISTEN);
                self.op_id(track.0);
                self.u32(*count);
            }
            OperationKind::RecordListeningTime { track, seconds } => {
                self.u8(kind::RECORD_LISTENING_TIME);
                self.op_id(track.0);
                self.u32(*seconds);
            }
            OperationKind::RegisterTag { name } => {
                self.u8(kind::REGISTER_TAG);
                self.text(name)?;
            }
            OperationKind::RenameTag { tag, name } => {
                self.u8(kind::RENAME_TAG);
                self.op_id(tag.0);
                self.text(name)?;
            }
            OperationKind::DeleteTag { tag } => {
                self.u8(kind::DELETE_TAG);
                self.op_id(tag.0);
            }
            OperationKind::AddTagToTrack { track, tag } => {
                self.u8(kind::ADD_TAG_TO_TRACK);
                self.op_id(track.0);
                self.op_id(tag.0);
            }
            OperationKind::RemoveTagFromTrack { track, tag } => {
                self.u8(kind::REMOVE_TAG_FROM_TRACK);
                self.op_id(track.0);
                self.op_id(tag.0);
            }
            OperationKind::AddDevice { device, key, name } => {
                self.u8(kind::ADD_DEVICE);
                self.u64(device.0);
                self.bytes.extend_from_slice(&key.0);
                self.text(name)?;
            }
            OperationKind::RenameDevice { device, name } => {
                self.u8(kind::RENAME_DEVICE);
                self.u64(device.0);
                self.text(name)?;
            }
            OperationKind::RemoveDevice { device } => {
                self.u8(kind::REMOVE_DEVICE);
                self.u64(device.0);
            }
            OperationKind::SetDiscoverySecret { secret } => {
                self.u8(kind::SET_DISCOVERY_SECRET);
                self.bytes.extend_from_slice(&secret.0);
            }
            OperationKind::AcquiredFile { blob } => {
                self.u8(kind::ACQUIRED_FILE);
                self.bytes.extend_from_slice(&blob.0);
            }
            OperationKind::ReleasedFile { blob } => {
                self.u8(kind::RELEASED_FILE);
                self.bytes.extend_from_slice(&blob.0);
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Fails if bytes are left.
    pub fn finish(self) -> Result<(), DecodeError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(DecodeError::TrailingBytes(self.bytes.len()))
        }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (head, rest) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or(DecodeError::Truncated)?;
        self.bytes = rest;
        Ok(*head)
    }

    fn take_slice(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        if self.bytes.len() < len {
            return Err(DecodeError::Truncated);
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(head)
    }

    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take::<1>()?[0])
    }

    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(DecodeError::UnknownTag {
                what: "boolean",
                tag,
            }),
        }
    }

    pub fn text(&mut self) -> Result<String, DecodeError> {
        let len = u16::from_le_bytes(self.take()?) as usize;
        let bytes = self.take_slice(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError::InvalidText)
    }

    /// Raw bytes with a `u32` length.
    pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let len = self.u32()? as usize;
        self.take_slice(len)
    }

    pub fn op_id(&mut self) -> Result<OpId, DecodeError> {
        let device = DeviceId(self.u64()?);
        Ok(OpId::new(device, self.u32()?))
    }

    pub fn clock(&mut self) -> Result<Clock, DecodeError> {
        let len = u16::from_le_bytes(self.take()?);
        let mut clock = Clock::new();
        let mut previous: Option<DeviceId> = None;
        for _ in 0..len {
            let entry = self.op_id()?;
            if entry.sequence == 0 || previous.is_some_and(|device| device >= entry.device) {
                return Err(DecodeError::NonCanonicalClock);
            }
            previous = Some(entry.device);
            clock.observe(entry);
        }
        Ok(clock)
    }

    fn option<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => read(self).map(Some),
            tag => Err(DecodeError::UnknownTag {
                what: "option",
                tag,
            }),
        }
    }

    fn blob(&mut self) -> Result<BlobId, DecodeError> {
        Ok(BlobId(self.take()?))
    }

    fn track(&mut self) -> Result<TrackId, DecodeError> {
        self.op_id().map(TrackId)
    }

    fn tag(&mut self) -> Result<TagId, DecodeError> {
        self.op_id().map(TagId)
    }

    pub fn operation(&mut self) -> Result<Operation, DecodeError> {
        let id = self.op_id()?;
        let timestamp = Timestamp(self.u64()?);
        let kind = match self.u8()? {
            kind::OBSERVED => OperationKind::Observed {
                clock: self.clock()?,
            },
            kind::REGISTER_TRACK => {
                let blob = self.blob()?;
                let size = self.u64()?;
                let duration_seconds = self.option(Self::u32)?;
                let track_number = self.option(Self::u32)?;
                let disc_number = self.option(Self::u32)?;
                let year = self.option(Self::u32)?;
                OperationKind::RegisterTrack(NewTrack {
                    blob,
                    size,
                    duration_seconds,
                    title: self.text()?,
                    artist: self.text()?,
                    album: self.option(Self::text)?,
                    album_artist: self.option(Self::text)?,
                    track_number,
                    disc_number,
                    year,
                })
            }
            kind::SET_TRACK_FIELD => {
                let track = self.track()?;
                let value = match field_from_tag(self.u8()?)? {
                    TrackField::Title => TrackValue::Title(self.text()?),
                    TrackField::Artist => TrackValue::Artist(self.text()?),
                    TrackField::Album => TrackValue::Album(self.text()?),
                    TrackField::AlbumArtist => TrackValue::AlbumArtist(self.text()?),
                    TrackField::TrackNumber => TrackValue::TrackNumber(self.u32()?),
                    TrackField::DiscNumber => TrackValue::DiscNumber(self.u32()?),
                    TrackField::Year => TrackValue::Year(self.u32()?),
                    TrackField::Cover => TrackValue::Cover {
                        blob: self.blob()?,
                        size: self.u64()?,
                    },
                };
                OperationKind::SetTrackField { track, value }
            }
            kind::CLEAR_TRACK_FIELD => OperationKind::ClearTrackField {
                track: self.track()?,
                field: field_from_tag(self.u8()?)?,
            },
            kind::DELETE_TRACK => OperationKind::DeleteTrack {
                track: self.track()?,
            },
            kind::RECORD_LISTEN => OperationKind::RecordListen {
                track: self.track()?,
                count: self.u32()?,
            },
            kind::RECORD_LISTENING_TIME => OperationKind::RecordListeningTime {
                track: self.track()?,
                seconds: self.u32()?,
            },
            kind::REGISTER_TAG => OperationKind::RegisterTag { name: self.text()? },
            kind::RENAME_TAG => OperationKind::RenameTag {
                tag: self.tag()?,
                name: self.text()?,
            },
            kind::DELETE_TAG => OperationKind::DeleteTag { tag: self.tag()? },
            kind::ADD_TAG_TO_TRACK => OperationKind::AddTagToTrack {
                track: self.track()?,
                tag: self.tag()?,
            },
            kind::REMOVE_TAG_FROM_TRACK => OperationKind::RemoveTagFromTrack {
                track: self.track()?,
                tag: self.tag()?,
            },
            kind::ADD_DEVICE => OperationKind::AddDevice {
                device: DeviceId(self.u64()?),
                key: DeviceKey(self.take()?),
                name: self.text()?,
            },
            kind::RENAME_DEVICE => OperationKind::RenameDevice {
                device: DeviceId(self.u64()?),
                name: self.text()?,
            },
            kind::REMOVE_DEVICE => OperationKind::RemoveDevice {
                device: DeviceId(self.u64()?),
            },
            kind::SET_DISCOVERY_SECRET => OperationKind::SetDiscoverySecret {
                secret: DiscoverySecret(self.take()?),
            },
            kind::ACQUIRED_FILE => OperationKind::AcquiredFile { blob: self.blob()? },
            kind::RELEASED_FILE => OperationKind::ReleasedFile { blob: self.blob()? },
            tag => {
                return Err(DecodeError::UnknownTag {
                    what: "operation kind",
                    tag,
                });
            }
        };
        Ok(Operation {
            id,
            timestamp,
            kind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: DeviceId = DeviceId(0x0123_4567_89ab_cdef);
    const TRACK: TrackId = TrackId(OpId {
        device: LAPTOP,
        sequence: 7,
    });
    const TAG: TagId = TagId(OpId {
        device: LAPTOP,
        sequence: 9,
    });

    fn op(kind: OperationKind) -> Operation {
        Operation {
            id: OpId::new(LAPTOP, 42),
            timestamp: Timestamp(1_730_000_000_000),
            kind,
        }
    }

    fn every_kind() -> Vec<OperationKind> {
        vec![
            OperationKind::Observed {
                clock: [(DeviceId(5), 3), (DeviceId(9), 1)].into_iter().collect(),
            },
            OperationKind::RegisterTrack(NewTrack {
                blob: BlobId([7; 32]),
                size: 12_345_678,
                duration_seconds: Some(215),
                title: "Song".into(),
                artist: "Band".into(),
                album: Some("Album".into()),
                album_artist: None,
                track_number: Some(3),
                disc_number: None,
                year: Some(1999),
            }),
            OperationKind::SetTrackField {
                track: TRACK,
                value: TrackValue::Title("Better title".into()),
            },
            OperationKind::SetTrackField {
                track: TRACK,
                value: TrackValue::Year(2001),
            },
            OperationKind::ClearTrackField {
                track: TRACK,
                field: TrackField::Album,
            },
            OperationKind::SetTrackField {
                track: TRACK,
                value: TrackValue::Cover {
                    blob: BlobId([1; 32]),
                    size: 4096,
                },
            },
            OperationKind::ClearTrackField {
                track: TRACK,
                field: TrackField::Cover,
            },
            OperationKind::DeleteTrack { track: TRACK },
            OperationKind::RecordListen {
                track: TRACK,
                count: 1,
            },
            OperationKind::RecordListeningTime {
                track: TRACK,
                seconds: 215,
            },
            OperationKind::RegisterTag {
                name: "jazz é".into(),
            },
            OperationKind::RenameTag {
                tag: TAG,
                name: "Jazz".into(),
            },
            OperationKind::DeleteTag { tag: TAG },
            OperationKind::AddTagToTrack {
                track: TRACK,
                tag: TAG,
            },
            OperationKind::RemoveTagFromTrack {
                track: TRACK,
                tag: TAG,
            },
            OperationKind::AddDevice {
                device: DeviceId(76),
                key: DeviceKey([3; 33]),
                name: "Phone".into(),
            },
            OperationKind::RenameDevice {
                device: DeviceId(77),
                name: "Old phone".into(),
            },
            OperationKind::RemoveDevice {
                device: DeviceId(77),
            },
            OperationKind::SetDiscoverySecret {
                secret: DiscoverySecret([9; 32]),
            },
            OperationKind::AcquiredFile {
                blob: BlobId([5; 32]),
            },
            OperationKind::ReleasedFile {
                blob: BlobId([6; 32]),
            },
        ]
    }

    #[test]
    fn file_kinds_have_their_bytes() {
        let kind_byte = |kind| encode(&op(kind)).unwrap()[HEADER_SIZE - 1];
        let blob = BlobId([5; 32]);
        assert_eq!(kind_byte(OperationKind::AcquiredFile { blob }), 16);
        assert_eq!(kind_byte(OperationKind::ReleasedFile { blob }), 17);
    }

    #[test]
    fn every_kind_round_trips() {
        for kind in every_kind() {
            let operation = op(kind);
            let bytes = encode(&operation).unwrap();
            assert_eq!(decode(&bytes).unwrap(), operation);
        }
    }

    /// The sizes promised by ADR 0001.
    #[test]
    fn fixed_sizes_match_the_spec() {
        let size = |kind| encode(&op(kind)).unwrap().len();
        assert_eq!(
            size(OperationKind::DeleteTag { tag: TAG }),
            HEADER_SIZE + 12
        );
        assert_eq!(size(OperationKind::DeleteTag { tag: TAG }), 33);
        assert_eq!(
            size(OperationKind::RecordListen {
                track: TRACK,
                count: 1
            }),
            37
        );
        assert_eq!(
            size(OperationKind::AddTagToTrack {
                track: TRACK,
                tag: TAG
            }),
            45
        );
        assert_eq!(
            size(OperationKind::RemoveTagFromTrack {
                track: TRACK,
                tag: TAG
            }),
            45
        );
        assert_eq!(
            size(OperationKind::RemoveDevice {
                device: DeviceId(1)
            }),
            HEADER_SIZE + 8
        );
        assert_eq!(
            size(OperationKind::AddDevice {
                device: DeviceId(76),
                key: DeviceKey([2; 33]),
                name: "Phone".into()
            }),
            HEADER_SIZE + 8 + 33 + 2 + 5
        );
        assert_eq!(
            size(OperationKind::SetDiscoverySecret {
                secret: DiscoverySecret([1; 32])
            }),
            HEADER_SIZE + 32
        );
        assert_eq!(
            size(OperationKind::AcquiredFile {
                blob: BlobId([1; 32])
            }),
            HEADER_SIZE + 32
        );
        assert_eq!(
            size(OperationKind::ReleasedFile {
                blob: BlobId([1; 32])
            }),
            HEADER_SIZE + 32
        );
        assert_eq!(
            size(OperationKind::SetTrackField {
                track: TRACK,
                value: TrackValue::Year(1999)
            }),
            38
        );
    }

    #[test]
    fn malformed_input_is_rejected() {
        let bytes = encode(&op(OperationKind::DeleteTag { tag: TAG })).unwrap();
        assert_eq!(
            decode(&bytes[..bytes.len() - 1]),
            Err(DecodeError::Truncated)
        );
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(decode(&longer), Err(DecodeError::TrailingBytes(1)));
        let mut unknown = bytes;
        unknown[HEADER_SIZE - 1] = 200;
        assert!(matches!(
            decode(&unknown),
            Err(DecodeError::UnknownTag { .. })
        ));
    }

    #[test]
    fn only_canonical_clocks_decode() {
        let observed = |entries: &[(u64, u32)]| {
            let mut bytes = encode(&op(OperationKind::Observed {
                clock: Clock::new(),
            }))
            .unwrap();
            bytes.truncate(HEADER_SIZE);
            bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            for (device, sequence) in entries {
                bytes.extend_from_slice(&device.to_le_bytes());
                bytes.extend_from_slice(&sequence.to_le_bytes());
            }
            decode(&bytes)
        };
        assert!(observed(&[(8, 1), (9, 4)]).is_ok());
        assert_eq!(
            observed(&[(9, 4), (9, 2)]),
            Err(DecodeError::NonCanonicalClock)
        );
        assert_eq!(
            observed(&[(9, 4), (8, 2)]),
            Err(DecodeError::NonCanonicalClock)
        );
        assert_eq!(observed(&[(8, 0)]), Err(DecodeError::NonCanonicalClock));
    }

    #[test]
    fn oversized_text_is_refused() {
        let name = "x".repeat(usize::from(u16::MAX) + 1);
        assert!(matches!(
            encode(&op(OperationKind::RegisterTag { name })),
            Err(EncodeError::TextTooLong(_))
        ));
    }
}
