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

use super::{DevicePlatform, Position, TagField, TagValue};
use std::fmt;

use super::clock::{Clock, Timestamp};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use super::operation::{
    Cover, MAX_DEVICES, MAX_OP_BYTES, NewTrack, Operation, OperationKind, PlaySource, TrackField,
    TrackValue,
};
use super::position::MAX_POSITION_BYTES;
use crate::lyrics::{LyricCue, LyricTimeUnit, MAX_LYRICS_BYTES, TimedLyrics};
use crate::{AlbumId, ArtistId, Loudness};

/// Encode the cue stream shared by the operation payload and catalog BLOB.
pub fn encode_timed_lyrics(lyrics: &TimedLyrics) -> Result<Vec<u8>, EncodeError> {
    let mut encoder = Encoder::default();
    encoder.u8(match lyrics.unit {
        LyricTimeUnit::Milliseconds => 1,
        LyricTimeUnit::MpegFrames => 2,
    });
    for cue in &lyrics.cues {
        encoder.u32(cue.timestamp);
        encoder.text(&cue.text)?;
    }
    Ok(encoder.finish())
}

/// Decode a complete cue stream.
pub fn decode_timed_lyrics(bytes: &[u8]) -> Result<TimedLyrics, DecodeError> {
    if bytes.len() > MAX_LYRICS_BYTES {
        return Err(DecodeError::InvalidTimedLyrics);
    }
    let mut decoder = Decoder::new(bytes);
    let unit = match decoder.u8()? {
        1 => LyricTimeUnit::Milliseconds,
        2 => LyricTimeUnit::MpegFrames,
        _ => return Err(DecodeError::InvalidTimedLyrics),
    };
    let mut lyrics = TimedLyrics {
        unit,
        cues: Vec::new(),
    };
    while !decoder.bytes.is_empty() {
        lyrics.cues.push(LyricCue {
            timestamp: decoder.u32()?,
            text: decoder.text()?,
        });
    }
    if !lyrics.is_valid() {
        return Err(DecodeError::InvalidTimedLyrics);
    }
    Ok(lyrics)
}

/// Size of the fields every operation starts with.
pub const HEADER_SIZE: usize = 21;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    TextTooLong(usize),
    TooManyDevices(usize),
    OperationTooLarge(usize),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TextTooLong(len) => write!(f, "text of {len} bytes exceeds {}", u16::MAX),
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
            Self::OperationTooLarge(len) => {
                write!(f, "operation of {len} bytes exceeds {MAX_OP_BYTES}")
            }
        }
    }
}

impl std::error::Error for EncodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    InvalidPosition,
    UnknownTag {
        what: &'static str,
        tag: u8,
    },
    InvalidText,
    InvalidTimedLyrics,
    TrailingBytes(usize),
    /// A clock whose devices are not strictly increasing or that has a zero
    /// sequence: a value `encode` never produces.
    NonCanonicalClock,
    TooManyDevices(usize),
    OperationTooLarge(usize),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPosition => f.write_str("invalid position"),
            Self::Truncated => f.write_str("input ends in the middle of a value"),
            Self::UnknownTag { what, tag } => write!(f, "unknown {what} {tag}"),
            Self::InvalidTimedLyrics => f.write_str("invalid timed lyrics"),
            Self::InvalidText => f.write_str("text is not valid UTF-8"),
            Self::TrailingBytes(count) => write!(f, "{count} unexpected bytes after the value"),
            Self::NonCanonicalClock => {
                f.write_str("clock entries are not in increasing order or have a zero sequence")
            }
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
            Self::OperationTooLarge(len) => {
                write!(f, "operation of {len} bytes exceeds {MAX_OP_BYTES}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

/// Encode one operation (header + payload).
pub fn encode(operation: &Operation) -> Result<Vec<u8>, EncodeError> {
    let mut encoder = Encoder::default();
    encoder.operation(operation)?;
    Ok(encoder.finish())
}

/// Decode one operation (header + payload), which must span all of `bytes`.
pub fn decode(bytes: &[u8]) -> Result<Operation, DecodeError> {
    let mut decoder = Decoder::new(bytes);
    let operation = decoder.operation()?;
    decoder.finish()?;
    Ok(operation)
}

/// Encode only the kind-specific payload of an operation (without the 21-byte
/// header, for storage alongside indexed `(device, sequence, timestamp, kind)`
/// columns).
pub fn encode_payload(kind: &OperationKind) -> Result<Vec<u8>, EncodeError> {
    let mut encoder = Encoder::default();
    encoder.payload(kind)?;
    let bytes = encoder.finish();
    if HEADER_SIZE + bytes.len() > MAX_OP_BYTES {
        return Err(EncodeError::OperationTooLarge(HEADER_SIZE + bytes.len()));
    }
    Ok(bytes)
}

/// Decode only the kind-specific payload stored alongside its `kind_code`.
pub fn decode_payload(code: u8, bytes: &[u8]) -> Result<OperationKind, DecodeError> {
    if HEADER_SIZE + bytes.len() > MAX_OP_BYTES {
        return Err(DecodeError::OperationTooLarge(HEADER_SIZE + bytes.len()));
    }
    let mut decoder = Decoder::new(bytes);
    let kind = decoder.payload(code)?;
    decoder.finish()?;
    Ok(kind)
}

mod kind {
    pub const OBSERVED: u8 = 0;
    pub const REGISTER_TRACK: u8 = 1;
    pub const SET_TRACK_FIELD: u8 = 2;
    pub const CLEAR_TRACK_FIELD: u8 = 3;
    pub const DELETE_TRACK: u8 = 4;
    pub const RECORD_PLAY: u8 = 5;
    pub const REGISTER_TAG: u8 = 6;
    pub const RENAME_TAG: u8 = 7;
    pub const DELETE_TAG: u8 = 8;
    pub const ADD_TAG_TO_TRACK: u8 = 9;
    pub const REMOVE_TAG_FROM_TRACK: u8 = 10;
    pub const ADD_DEVICE: u8 = 11;
    pub const DESCRIBE_DEVICE: u8 = 12;
    pub const REMOVE_DEVICE: u8 = 13;
    pub const INITIALIZE_DISCOVERY_SECRET: u8 = 14;
    pub const ACQUIRED_FILE: u8 = 15;
    pub const RELEASED_FILE: u8 = 16;
    pub const MOVE_TRACK_IN_TAG: u8 = 17;
    pub const SET_TAG_FIELD: u8 = 18;
    pub const CLEAR_TAG_FIELD: u8 = 19;
    pub const RECORD_PLAY_INTENT: u8 = 20;
    pub const SET_ARTIST_IMAGE: u8 = 21;
    pub const SET_ARTIST_BANNER: u8 = 22;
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
        OperationKind::RecordPlay { .. } => kind::RECORD_PLAY,
        OperationKind::RecordPlayIntent { .. } => kind::RECORD_PLAY_INTENT,
        OperationKind::SetArtistImage { .. } => kind::SET_ARTIST_IMAGE,
        OperationKind::SetArtistBanner { .. } => kind::SET_ARTIST_BANNER,
        OperationKind::RegisterTag { .. } => kind::REGISTER_TAG,
        OperationKind::RenameTag { .. } => kind::RENAME_TAG,
        OperationKind::SetTagField { .. } => kind::SET_TAG_FIELD,
        OperationKind::ClearTagField { .. } => kind::CLEAR_TAG_FIELD,
        OperationKind::DeleteTag { .. } => kind::DELETE_TAG,
        OperationKind::MoveTrackInTag { .. } => kind::MOVE_TRACK_IN_TAG,
        OperationKind::AddTagToTrack { .. } => kind::ADD_TAG_TO_TRACK,
        OperationKind::RemoveTagFromTrack { .. } => kind::REMOVE_TAG_FROM_TRACK,
        OperationKind::AddDevice { .. } => kind::ADD_DEVICE,
        OperationKind::DescribeDevice { .. } => kind::DESCRIBE_DEVICE,
        OperationKind::RemoveDevice { .. } => kind::REMOVE_DEVICE,
        OperationKind::InitializeDiscoverySecret { .. } => kind::INITIALIZE_DISCOVERY_SECRET,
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
        TrackField::ArtistSortName => 8,
        TrackField::AlbumArtistSortName => 9,
        TrackField::Loudness => 10,
    }
}

fn tag_field_code(field: TagField) -> u8 {
    match field {
        TagField::Description => 0,
        TagField::Image => 1,
    }
}

fn tag_field_from_code(tag: u8) -> Result<TagField, DecodeError> {
    match tag {
        0 => Ok(TagField::Description),
        1 => Ok(TagField::Image),
        tag => Err(DecodeError::UnknownTag {
            what: "tag field",
            tag,
        }),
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

    pub fn i16(&mut self, value: i16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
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
        if clock.len() > MAX_DEVICES {
            return Err(EncodeError::TooManyDevices(clock.len()));
        }
        let len = clock.len() as u16;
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

    fn option_cover(&mut self, cover: Option<Cover>) {
        match cover {
            None => self.u8(0),
            Some(cover) => {
                self.u8(1);
                self.bytes.extend_from_slice(&cover.blob.0);
                self.u64(cover.size);
            }
        }
    }

    pub fn position(&mut self, position: &Position) {
        self.bytes
            .extend_from_slice(&(position.as_bytes().len() as u16).to_le_bytes());
        self.bytes.extend_from_slice(position.as_bytes());
    }

    pub fn operation(&mut self, operation: &Operation) -> Result<(), EncodeError> {
        let start = self.bytes.len();
        self.op_id(operation.id);
        self.u64(operation.timestamp.0);
        self.u8(kind_code(&operation.kind));
        self.payload(&operation.kind)?;
        let len = self.bytes.len() - start;
        if len > MAX_OP_BYTES {
            return Err(EncodeError::OperationTooLarge(len));
        }
        Ok(())
    }

    fn payload(&mut self, kind: &OperationKind) -> Result<(), EncodeError> {
        match kind {
            OperationKind::Observed { clock } => {
                self.clock(clock)?;
            }
            OperationKind::RegisterTrack(track) => {
                self.bytes.extend_from_slice(&track.blob.0);
                self.u64(track.size);
                self.u32(track.duration_seconds);
                self.option_u32(track.track_number);
                self.option_u32(track.disc_number);
                self.option_u32(track.year);
                self.text(&track.title)?;
                self.text(&track.artist)?;
                self.option_text(track.album.as_deref())?;
                self.option_text(track.album_artist.as_deref())?;
                self.option_text(track.artist_sort_name.as_deref())?;
                self.option_text(track.album_artist_sort_name.as_deref())?;
                self.option_cover(track.cover);
                self.option_text(track.lyrics.as_deref())?;
                match &track.timed_lyrics {
                    Some(lyrics) => {
                        self.u8(1);
                        self.bytes(&encode_timed_lyrics(lyrics)?);
                    }
                    None => self.u8(0),
                }
            }
            OperationKind::SetTrackField { track, value } => {
                self.op_id(track.0);
                self.u8(field_tag(value.field()));
                match value {
                    TrackValue::Title(text)
                    | TrackValue::Artist(text)
                    | TrackValue::Album(text)
                    | TrackValue::AlbumArtist(text)
                    | TrackValue::ArtistSortName(text)
                    | TrackValue::AlbumArtistSortName(text) => self.text(text)?,
                    TrackValue::TrackNumber(number)
                    | TrackValue::DiscNumber(number)
                    | TrackValue::Year(number) => self.u32(*number),
                    TrackValue::Cover { blob, size } => {
                        self.bytes.extend_from_slice(&blob.0);
                        self.u64(*size);
                    }
                    TrackValue::Loudness(loudness) => self.i16(loudness.hundredths()),
                }
            }
            OperationKind::ClearTrackField { track, field } => {
                self.op_id(track.0);
                self.u8(field_tag(*field));
            }
            OperationKind::DeleteTrack { track } => {
                self.op_id(track.0);
            }
            OperationKind::RecordPlay {
                track,
                listens,
                seconds,
            } => {
                self.op_id(track.0);
                self.u32(*listens);
                self.u32(*seconds);
            }
            OperationKind::RegisterTag { name } => {
                self.text(name)?;
            }
            OperationKind::RenameTag { tag, name } => {
                self.op_id(tag.0);
                self.text(name)?;
            }
            OperationKind::DeleteTag { tag } => {
                self.op_id(tag.0);
            }
            OperationKind::SetTagField { tag, value } => {
                self.op_id(tag.0);
                self.u8(tag_field_code(value.field()));
                match value {
                    TagValue::Description(text) => self.text(text)?,
                    TagValue::Image { blob, size } => {
                        self.bytes.extend_from_slice(&blob.0);
                        self.u64(*size);
                    }
                }
            }
            OperationKind::SetArtistImage { artist, image }
            | OperationKind::SetArtistBanner { artist, image } => {
                self.text(&artist.0)?;
                self.option_cover(*image);
            }
            OperationKind::RecordPlayIntent { source } => match source {
                PlaySource::Album(AlbumId(id)) => {
                    self.u8(0);
                    self.text(id)?;
                }
                PlaySource::Artist(ArtistId(id)) => {
                    self.u8(1);
                    self.text(id)?;
                }
                PlaySource::Tag(tag) => {
                    self.u8(2);
                    self.op_id(tag.0);
                }
            },
            OperationKind::ClearTagField { tag, field } => {
                self.op_id(tag.0);
                self.u8(tag_field_code(*field));
            }
            OperationKind::AddTagToTrack {
                track,
                tag,
                position,
            }
            | OperationKind::MoveTrackInTag {
                track,
                tag,
                position,
            } => {
                self.op_id(track.0);
                self.op_id(tag.0);
                self.position(position);
            }
            OperationKind::RemoveTagFromTrack { track, tag } => {
                self.op_id(track.0);
                self.op_id(tag.0);
            }
            OperationKind::AddDevice { device, key, name } => {
                self.u64(device.0);
                self.bytes.extend_from_slice(&key.0);
                self.text(name)?;
            }
            OperationKind::DescribeDevice {
                device,
                name,
                platform,
            } => {
                self.u64(device.0);
                self.text(name)?;
                self.u8(*platform as u8);
            }
            OperationKind::RemoveDevice { device } => {
                self.u64(device.0);
            }
            OperationKind::InitializeDiscoverySecret { secret } => {
                self.bytes.extend_from_slice(&secret.0);
            }
            OperationKind::AcquiredFile { blob } | OperationKind::ReleasedFile { blob } => {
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

    pub fn i16(&mut self) -> Result<i16, DecodeError> {
        Ok(i16::from_le_bytes(self.take()?))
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
        let len = usize::from(u16::from_le_bytes(self.take()?));
        if len > MAX_DEVICES {
            return Err(DecodeError::TooManyDevices(len));
        }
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

    pub fn position(&mut self) -> Result<Position, DecodeError> {
        let len = u16::from_le_bytes(self.take()?) as usize;
        if len > MAX_POSITION_BYTES {
            return Err(DecodeError::InvalidPosition);
        }
        Position::from_bytes(self.take_slice(len)?.to_vec())
            .map_err(|_| DecodeError::InvalidPosition)
    }

    fn cover(&mut self) -> Result<Cover, DecodeError> {
        Ok(Cover {
            blob: self.blob()?,
            size: self.u64()?,
        })
    }

    pub fn operation(&mut self) -> Result<Operation, DecodeError> {
        let start = self.bytes.len();
        let id = self.op_id()?;
        let timestamp = Timestamp(self.u64()?);
        let code = self.u8()?;
        let kind = self.payload(code)?;
        let len = start - self.bytes.len();
        if len > MAX_OP_BYTES {
            return Err(DecodeError::OperationTooLarge(len));
        }
        Ok(Operation {
            id,
            timestamp,
            kind,
        })
    }

    fn payload(&mut self, code: u8) -> Result<OperationKind, DecodeError> {
        let kind = match code {
            kind::OBSERVED => OperationKind::Observed {
                clock: self.clock()?,
            },
            kind::REGISTER_TRACK => {
                let blob = self.blob()?;
                let size = self.u64()?;
                let duration_seconds = self.u32()?;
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
                    artist_sort_name: self.option(Self::text)?,
                    album_artist_sort_name: self.option(Self::text)?,
                    track_number,
                    disc_number,
                    year,
                    cover: self.option(Self::cover)?,
                    lyrics: self.option(Self::text)?,
                    timed_lyrics: self.option(|decoder| decode_timed_lyrics(decoder.bytes()?))?,
                })
            }
            kind::SET_TRACK_FIELD => {
                let track = self.track()?;
                let value = match field_from_tag(self.u8()?)? {
                    TrackField::Title => TrackValue::Title(self.text()?),
                    TrackField::Artist => TrackValue::Artist(self.text()?),
                    TrackField::Album => TrackValue::Album(self.text()?),
                    TrackField::AlbumArtist => TrackValue::AlbumArtist(self.text()?),
                    TrackField::ArtistSortName => TrackValue::ArtistSortName(self.text()?),
                    TrackField::AlbumArtistSortName => {
                        TrackValue::AlbumArtistSortName(self.text()?)
                    }
                    TrackField::TrackNumber => TrackValue::TrackNumber(self.u32()?),
                    TrackField::DiscNumber => TrackValue::DiscNumber(self.u32()?),
                    TrackField::Year => TrackValue::Year(self.u32()?),
                    TrackField::Cover => TrackValue::Cover {
                        blob: self.blob()?,
                        size: self.u64()?,
                    },
                    TrackField::Loudness => {
                        TrackValue::Loudness(Loudness::from_hundredths(self.i16()?))
                    }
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
            kind::RECORD_PLAY => OperationKind::RecordPlay {
                track: self.track()?,
                listens: self.u32()?,
                seconds: self.u32()?,
            },
            kind::REGISTER_TAG => OperationKind::RegisterTag { name: self.text()? },
            kind::RENAME_TAG => OperationKind::RenameTag {
                tag: self.tag()?,
                name: self.text()?,
            },
            kind::DELETE_TAG => OperationKind::DeleteTag { tag: self.tag()? },
            kind::SET_TAG_FIELD => {
                let tag = self.tag()?;
                let value = match tag_field_from_code(self.u8()?)? {
                    TagField::Description => TagValue::Description(self.text()?),
                    TagField::Image => TagValue::Image {
                        blob: self.blob()?,
                        size: self.u64()?,
                    },
                };
                OperationKind::SetTagField { tag, value }
            }
            kind::SET_ARTIST_IMAGE => OperationKind::SetArtistImage {
                artist: ArtistId(self.text()?),
                image: self.option(Self::cover)?,
            },
            kind::SET_ARTIST_BANNER => OperationKind::SetArtistBanner {
                artist: ArtistId(self.text()?),
                image: self.option(Self::cover)?,
            },
            kind::RECORD_PLAY_INTENT => OperationKind::RecordPlayIntent {
                source: match self.u8()? {
                    0 => PlaySource::Album(AlbumId(self.text()?)),
                    1 => PlaySource::Artist(ArtistId(self.text()?)),
                    2 => PlaySource::Tag(self.tag()?),
                    tag => {
                        return Err(DecodeError::UnknownTag {
                            what: "play source",
                            tag,
                        });
                    }
                },
            },
            kind::CLEAR_TAG_FIELD => OperationKind::ClearTagField {
                tag: self.tag()?,
                field: tag_field_from_code(self.u8()?)?,
            },
            kind::ADD_TAG_TO_TRACK => OperationKind::AddTagToTrack {
                track: self.track()?,
                tag: self.tag()?,
                position: self.position()?,
            },
            kind::MOVE_TRACK_IN_TAG => OperationKind::MoveTrackInTag {
                track: self.track()?,
                tag: self.tag()?,
                position: self.position()?,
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
            kind::DESCRIBE_DEVICE => OperationKind::DescribeDevice {
                device: DeviceId(self.u64()?),
                name: self.text()?,
                platform: {
                    let tag = self.u8()?;
                    DevicePlatform::from_code(tag).ok_or(DecodeError::UnknownTag {
                        what: "device platform",
                        tag,
                    })?
                },
            },
            kind::REMOVE_DEVICE => OperationKind::RemoveDevice {
                device: DeviceId(self.u64()?),
            },
            kind::INITIALIZE_DISCOVERY_SECRET => OperationKind::InitializeDiscoverySecret {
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
        Ok(kind)
    }
}

#[cfg(test)]
mod tests;
