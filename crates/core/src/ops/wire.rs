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
//! files    u16 count (1 to MAX_FILES_PER_OPERATION), then the blob ids in
//!          strictly increasing byte order
//! tracks   u16 count (1 to MAX_TRACKS_PER_OPERATION), then the track ids in
//!          strictly increasing order
//! entries  u16 count (1 to MAX_TAG_ADDS_PER_OPERATION), then (track id, position)
//!          pairs with track ids in strictly increasing order
//! artists  u8 count (0 to MAX_TRACK_ARTISTS), then per artist its name (text)
//!          and its optional sort name (option of text); see ADR 0017
//! ```
//!
//! [`Encoder`] and [`Decoder`] are public so that protocol crates can frame
//! their messages the same way.

use super::{ArtistValue, DevicePlatform, Position, TagValue, TrackArtist, TrackArtists};
use std::fmt;

use super::artists::{InvalidTrackArtists, MAX_TRACK_ARTISTS};
use super::clock::{Clock, Timestamp};
use super::ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, TagId, TrackId};
use super::operation::{
    Cover, MAX_BROWSING_ID_BYTES, MAX_DEVICES, MAX_FILES_PER_OPERATION, MAX_OP_BYTES,
    MAX_TAG_ADDS_PER_OPERATION, MAX_TAG_NAME_CHARS, MAX_TEXT_BYTES, MAX_TRACKS_PER_OPERATION,
    NewTrack, Operation, OperationKind, PlaySource, TrackField, TrackValue,
};
use super::position::MAX_POSITION_BYTES;
use crate::lyrics::{LyricCue, LyricTimeUnit, MAX_LYRICS_BYTES, TimedLyrics};
use crate::{AlbumId, ArtistId, DuelOutcome, Loudness};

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
    /// A list too long for its `u16` count.
    ListTooLong {
        what: &'static str,
        len: usize,
    },
    OperationTooLarge(usize),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TextTooLong(len) => write!(f, "text of {len} bytes exceeds {}", u16::MAX),
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
            Self::ListTooLong { what, len } => {
                write!(f, "list of {len} {what} exceeds {}", u16::MAX)
            }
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
    /// An artist list that breaks the rules of [`TrackArtists`].
    InvalidArtists(InvalidTrackArtists),
    TrailingBytes(usize),
    /// A clock whose devices are not strictly increasing or that has a zero
    /// sequence: a value `encode` never produces.
    NonCanonicalClock,
    TooManyDevices(usize),
    /// A list that is empty or longer than its maximum count.
    BadListCount {
        what: &'static str,
        len: usize,
        max: usize,
    },
    /// A list whose ids are not in strictly increasing order, which
    /// `Operation::validate` refuses before anything is encoded.
    NonCanonicalList(&'static str),
    OperationTooLarge(usize),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPosition => f.write_str("invalid position"),
            Self::Truncated => f.write_str("input ends in the middle of a value"),
            Self::UnknownTag { what, tag } => write!(f, "unknown {what} {tag}"),
            Self::InvalidTimedLyrics => f.write_str("invalid timed lyrics"),
            Self::InvalidArtists(error) => error.fmt(f),
            Self::InvalidText => f.write_str("text is not valid UTF-8"),
            Self::TrailingBytes(count) => write!(f, "{count} unexpected bytes after the value"),
            Self::NonCanonicalClock => {
                f.write_str("clock entries are not in increasing order or have a zero sequence")
            }
            Self::TooManyDevices(len) => write!(f, "clock of {len} devices exceeds {MAX_DEVICES}"),
            Self::BadListCount { what, len, max } => {
                write!(f, "list of {len} {what} is empty or exceeds {max}")
            }
            Self::NonCanonicalList(what) => {
                write!(f, "{what} list is not in strictly increasing order")
            }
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
    pub const DELETE_TRACK: u8 = 3;
    pub const RECORD_PLAY: u8 = 4;
    pub const RECORD_PLAY_INTENT: u8 = 5;
    pub const SET_ARTIST_FIELD: u8 = 6;
    pub const REGISTER_TAG: u8 = 7;
    pub const SET_TAG_FIELD: u8 = 8;
    pub const DELETE_TAG: u8 = 9;
    pub const ADD_TAG_TO_TRACK: u8 = 10;
    pub const MOVE_TRACK_IN_TAG: u8 = 11;
    pub const REMOVE_TAG_FROM_TRACK: u8 = 12;
    pub const ADD_DEVICE: u8 = 13;
    pub const DESCRIBE_DEVICE: u8 = 14;
    pub const REMOVE_DEVICE: u8 = 15;
    pub const INITIALIZE_DISCOVERY_SECRET: u8 = 16;
    pub const ACQUIRED_FILES: u8 = 17;
    pub const RELEASED_FILES: u8 = 18;
    pub const RECORD_DUEL: u8 = 19;
    /// The highest code in use; codes `0..=LAST` are all assigned.
    pub const LAST: u8 = RECORD_DUEL;
}

/// Const `max` for `usize` (`Ord::max` is not const).
const fn larger(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

/// Worst-case encoded payload size of the operation kind `code`, from the
/// field caps, mirroring what [`Encoder::payload`] writes (length prefixes,
/// option tags, enum tags). Panics, at compile time when evaluated in a
/// constant, on an unknown code. Every worst case is reachable by a valid
/// operation, so the bound is exact (the wire tests check it).
pub const fn max_payload_bytes(code: u8) -> usize {
    const OP_ID: usize = 12;
    const BLOB: usize = 32;
    const COVER: usize = BLOB + 8;
    /// A text: `u16` length, then the bytes.
    const fn text(max_bytes: usize) -> usize {
        2 + max_bytes
    }
    // Tag names are capped in characters; a character is at most 4 UTF-8 bytes.
    const TAG_NAME: usize = text(MAX_TAG_NAME_CHARS * 4);
    const POSITION: usize = text(MAX_POSITION_BYTES);
    // Plain lyrics (an option tag and a text) or a timed cue stream (an option
    // tag, a `u32` length and at most MAX_LYRICS_BYTES of cues).
    const LYRICS: usize = 1 + text(MAX_LYRICS_BYTES);
    const TIMED_LYRICS: usize = 1 + 4 + MAX_LYRICS_BYTES;
    const OPTION_TEXT: usize = 1 + text(MAX_TEXT_BYTES);
    // The count, then per artist a text and an option tag, plus the length
    // prefix of a sort name: the names and sort names share 2 * MAX_TEXT_BYTES.
    const ARTISTS: usize = 1 + MAX_TRACK_ARTISTS * (2 + 1 + 2) + 2 * MAX_TEXT_BYTES;
    const OPTION_U32: usize = 1 + 4;
    const OPTION_COVER: usize = 1 + COVER;
    const OPTION_LOUDNESS: usize = 1 + 2;
    match code {
        kind::OBSERVED => 2 + MAX_DEVICES * OP_ID,
        kind::REGISTER_TRACK => {
            BLOB + 8
                + 4
                + 3 * OPTION_U32
                + text(MAX_TEXT_BYTES)
                + 3 * OPTION_TEXT
                + ARTISTS
                + OPTION_COVER
                + LYRICS
                + TIMED_LYRICS
                + OPTION_LOUDNESS
        }
        kind::RECORD_DUEL => 2 * OP_ID + 1,
        // The field tag, then the largest value: the artist list, an optional
        // text (album, album artist, album artist sort name), a required
        // text, an optional number, an optional cover, or loudness.
        kind::SET_TRACK_FIELD => OP_ID + 1 + larger(ARTISTS, larger(OPTION_TEXT, OPTION_COVER)),
        kind::DELETE_TRACK => 2 + MAX_TRACKS_PER_OPERATION * OP_ID,
        kind::RECORD_PLAY => OP_ID + 4,
        // The source tag, then an album or artist browsing id (a tag source is
        // smaller).
        kind::RECORD_PLAY_INTENT => 1 + text(MAX_BROWSING_ID_BYTES),
        kind::SET_ARTIST_FIELD => text(MAX_BROWSING_ID_BYTES) + 1 + OPTION_COVER,
        kind::REGISTER_TAG => TAG_NAME + COVER,
        kind::SET_TAG_FIELD => OP_ID + 1 + larger(OPTION_TEXT, COVER),
        kind::DELETE_TAG => OP_ID,
        kind::ADD_TAG_TO_TRACK => OP_ID + 2 + MAX_TAG_ADDS_PER_OPERATION * (OP_ID + POSITION),
        kind::MOVE_TRACK_IN_TAG => 2 * OP_ID + POSITION,
        kind::REMOVE_TAG_FROM_TRACK => OP_ID + 2 + MAX_TRACKS_PER_OPERATION * OP_ID,
        kind::ADD_DEVICE => 8 + 33 + text(MAX_TEXT_BYTES),
        kind::DESCRIBE_DEVICE => 8 + text(MAX_TEXT_BYTES) + 1,
        kind::REMOVE_DEVICE => 8,
        kind::INITIALIZE_DISCOVERY_SECRET => 32,
        kind::ACQUIRED_FILES | kind::RELEASED_FILES => 2 + MAX_FILES_PER_OPERATION * BLOB,
        _ => panic!("unknown operation kind code"),
    }
}

// No cap can grow so much that an operation exceeds MAX_OP_BYTES.
const _: () = {
    let mut code = 0;
    while code <= kind::LAST {
        assert!(HEADER_SIZE + max_payload_bytes(code) <= MAX_OP_BYTES);
        code += 1;
    }
};

/// The byte that identifies an operation's kind in its encoding (the last
/// byte of the header). Storage can index it.
pub fn kind_code(kind: &OperationKind) -> u8 {
    match kind {
        OperationKind::Observed { .. } => kind::OBSERVED,
        OperationKind::RegisterTrack(_) => kind::REGISTER_TRACK,
        OperationKind::RecordDuel { .. } => kind::RECORD_DUEL,
        OperationKind::SetTrackField { .. } => kind::SET_TRACK_FIELD,
        OperationKind::DeleteTrack { .. } => kind::DELETE_TRACK,
        OperationKind::RecordPlay { .. } => kind::RECORD_PLAY,
        OperationKind::RecordPlayIntent { .. } => kind::RECORD_PLAY_INTENT,
        OperationKind::SetArtistField { .. } => kind::SET_ARTIST_FIELD,
        OperationKind::RegisterTag { .. } => kind::REGISTER_TAG,
        OperationKind::SetTagField { .. } => kind::SET_TAG_FIELD,
        OperationKind::DeleteTag { .. } => kind::DELETE_TAG,
        OperationKind::AddTagToTrack { .. } => kind::ADD_TAG_TO_TRACK,
        OperationKind::MoveTrackInTag { .. } => kind::MOVE_TRACK_IN_TAG,
        OperationKind::RemoveTagFromTrack { .. } => kind::REMOVE_TAG_FROM_TRACK,
        OperationKind::AddDevice { .. } => kind::ADD_DEVICE,
        OperationKind::DescribeDevice { .. } => kind::DESCRIBE_DEVICE,
        OperationKind::RemoveDevice { .. } => kind::REMOVE_DEVICE,
        OperationKind::InitializeDiscoverySecret { .. } => kind::INITIALIZE_DISCOVERY_SECRET,
        OperationKind::AcquiredFiles { .. } => kind::ACQUIRED_FILES,
        OperationKind::ReleasedFiles { .. } => kind::RELEASED_FILES,
    }
}

/// [`kind_code`] of `Observed`.
pub const OBSERVED_KIND: u8 = kind::OBSERVED;

/// [`kind_code`] of `RecordDuel`.
pub const RECORD_DUEL_KIND: u8 = kind::RECORD_DUEL;

fn field_tag(field: TrackField) -> u8 {
    match field {
        TrackField::Title => 0,
        TrackField::Artists => 1,
        TrackField::Album => 2,
        TrackField::AlbumArtist => 3,
        TrackField::TrackNumber => 4,
        TrackField::DiscNumber => 5,
        TrackField::Year => 6,
        TrackField::Cover => 7,
        TrackField::AlbumArtistSortName => 8,
        TrackField::Loudness => 9,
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

    pub fn u16(&mut self, value: u16) {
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

    fn cover(&mut self, cover: Cover) {
        self.bytes.extend_from_slice(&cover.blob.0);
        self.u64(cover.size);
    }

    fn option_cover(&mut self, cover: Option<Cover>) {
        match cover {
            None => self.u8(0),
            Some(cover) => {
                self.u8(1);
                self.cover(cover);
            }
        }
    }

    fn option_loudness(&mut self, loudness: Option<Loudness>) {
        match loudness {
            None => self.u8(0),
            Some(loudness) => {
                self.u8(1);
                self.i16(loudness.hundredths());
            }
        }
    }

    fn artists(&mut self, artists: &TrackArtists) -> Result<(), EncodeError> {
        let len = u8::try_from(artists.len()).map_err(|_| EncodeError::ListTooLong {
            what: "artists",
            len: artists.len(),
        })?;
        self.u8(len);
        for artist in artists {
            self.text(&artist.name)?;
            self.option_text(artist.sort_name.as_deref())?;
        }
        Ok(())
    }

    fn tracks(&mut self, tracks: &[TrackId]) -> Result<(), EncodeError> {
        let len = u16::try_from(tracks.len()).map_err(|_| EncodeError::ListTooLong {
            what: "tracks",
            len: tracks.len(),
        })?;
        self.bytes.extend_from_slice(&len.to_le_bytes());
        for track in tracks {
            self.op_id(track.0);
        }
        Ok(())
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
                self.artists(&track.artists)?;
                self.option_text(track.album.as_deref())?;
                self.option_text(track.album_artist.as_deref())?;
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
                self.option_loudness(track.loudness);
            }
            OperationKind::RecordDuel {
                left,
                right,
                outcome,
            } => {
                self.op_id(left.0);
                self.op_id(right.0);
                self.u8(match outcome {
                    DuelOutcome::Left => 0,
                    DuelOutcome::Right => 1,
                    DuelOutcome::Draw => 2,
                });
            }
            OperationKind::SetTrackField { track, value } => {
                self.op_id(track.0);
                self.u8(field_tag(value.field()));
                match value {
                    TrackValue::Title(text) => self.text(text)?,
                    TrackValue::Artists(artists) => self.artists(artists)?,
                    TrackValue::Album(text)
                    | TrackValue::AlbumArtist(text)
                    | TrackValue::AlbumArtistSortName(text) => self.option_text(text.as_deref())?,
                    TrackValue::TrackNumber(number)
                    | TrackValue::DiscNumber(number)
                    | TrackValue::Year(number) => self.option_u32(*number),
                    TrackValue::Cover(cover) => self.option_cover(*cover),
                    TrackValue::Loudness(loudness) => self.option_loudness(*loudness),
                }
            }
            OperationKind::DeleteTrack { tracks } => {
                self.tracks(tracks)?;
            }
            OperationKind::RecordPlay { track, seconds } => {
                self.op_id(track.0);
                self.u32(*seconds);
            }
            OperationKind::RegisterTag { name, image } => {
                self.text(name)?;
                self.cover(*image);
            }
            OperationKind::DeleteTag { tag } => {
                self.op_id(tag.0);
            }
            OperationKind::SetTagField { tag, value } => {
                self.op_id(tag.0);
                match value {
                    TagValue::Name(name) => {
                        self.u8(0);
                        self.text(name)?;
                    }
                    TagValue::Description(text) => {
                        self.u8(1);
                        self.option_text(text.as_deref())?;
                    }
                    TagValue::Image(cover) => {
                        self.u8(2);
                        self.cover(*cover);
                    }
                }
            }
            OperationKind::SetArtistField { artist, value } => {
                self.text(&artist.0)?;
                match value {
                    ArtistValue::Image(image) => {
                        self.u8(0);
                        self.option_cover(*image);
                    }
                    ArtistValue::Banner(image) => {
                        self.u8(1);
                        self.option_cover(*image);
                    }
                }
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
            OperationKind::AddTagToTrack { tag, entries } => {
                self.op_id(tag.0);
                let len = u16::try_from(entries.len()).map_err(|_| EncodeError::ListTooLong {
                    what: "tag entries",
                    len: entries.len(),
                })?;
                self.bytes.extend_from_slice(&len.to_le_bytes());
                for (track, position) in entries {
                    self.op_id(track.0);
                    self.position(position);
                }
            }
            OperationKind::MoveTrackInTag {
                track,
                tag,
                position,
            } => {
                self.op_id(track.0);
                self.op_id(tag.0);
                self.position(position);
            }
            OperationKind::RemoveTagFromTrack { tag, tracks } => {
                self.op_id(tag.0);
                self.tracks(tracks)?;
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
            OperationKind::AcquiredFiles { blobs } | OperationKind::ReleasedFiles { blobs } => {
                let len = u16::try_from(blobs.len()).map_err(|_| EncodeError::ListTooLong {
                    what: "files",
                    len: blobs.len(),
                })?;
                self.bytes.extend_from_slice(&len.to_le_bytes());
                for blob in blobs {
                    self.bytes.extend_from_slice(&blob.0);
                }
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

    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.take()?))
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

    /// An artist list: the count is checked before anything is read.
    fn artists(&mut self) -> Result<TrackArtists, DecodeError> {
        let len = usize::from(self.u8()?);
        if len > MAX_TRACK_ARTISTS {
            return Err(DecodeError::InvalidArtists(InvalidTrackArtists::TooMany(
                len,
            )));
        }
        let mut artists = Vec::with_capacity(len);
        for _ in 0..len {
            artists.push(TrackArtist {
                name: self.text()?,
                sort_name: self.option(Self::text)?,
            });
        }
        TrackArtists::new(artists).map_err(DecodeError::InvalidArtists)
    }

    fn blob(&mut self) -> Result<BlobId, DecodeError> {
        Ok(BlobId(self.take()?))
    }

    /// A canonical file list: the count is checked before anything is read,
    /// so a hostile count cannot make the decoder allocate much.
    fn blobs(&mut self) -> Result<Vec<BlobId>, DecodeError> {
        let len = usize::from(u16::from_le_bytes(self.take()?));
        if len == 0 || len > MAX_FILES_PER_OPERATION {
            return Err(DecodeError::BadListCount {
                what: "files",
                len,
                max: MAX_FILES_PER_OPERATION,
            });
        }
        let mut blobs: Vec<BlobId> = Vec::with_capacity(len);
        for _ in 0..len {
            let blob = self.blob()?;
            if blobs.last().is_some_and(|previous| *previous >= blob) {
                return Err(DecodeError::NonCanonicalList("files"));
            }
            blobs.push(blob);
        }
        Ok(blobs)
    }

    /// A canonical track list: checked before allocating, strictly increasing.
    fn tracks(&mut self) -> Result<Vec<TrackId>, DecodeError> {
        let len = usize::from(u16::from_le_bytes(self.take()?));
        if len == 0 || len > MAX_TRACKS_PER_OPERATION {
            return Err(DecodeError::BadListCount {
                what: "tracks",
                len,
                max: MAX_TRACKS_PER_OPERATION,
            });
        }
        let mut tracks: Vec<TrackId> = Vec::with_capacity(len);
        for _ in 0..len {
            let track = self.track()?;
            if tracks.last().is_some_and(|previous| *previous >= track) {
                return Err(DecodeError::NonCanonicalList("tracks"));
            }
            tracks.push(track);
        }
        Ok(tracks)
    }

    /// A canonical list of `(track, position)` entries for `AddTagToTrack`.
    fn tag_entries(&mut self) -> Result<Vec<(TrackId, Position)>, DecodeError> {
        let len = usize::from(u16::from_le_bytes(self.take()?));
        if len == 0 || len > MAX_TAG_ADDS_PER_OPERATION {
            return Err(DecodeError::BadListCount {
                what: "tag entries",
                len,
                max: MAX_TAG_ADDS_PER_OPERATION,
            });
        }
        let mut entries: Vec<(TrackId, Position)> = Vec::with_capacity(len);
        for _ in 0..len {
            let track = self.track()?;
            if entries
                .last()
                .is_some_and(|(previous, _)| *previous >= track)
            {
                return Err(DecodeError::NonCanonicalList("tag entries"));
            }
            let position = self.position()?;
            entries.push((track, position));
        }
        Ok(entries)
    }

    fn loudness(&mut self) -> Result<Loudness, DecodeError> {
        Ok(Loudness::from_hundredths(self.i16()?))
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
                    artists: self.artists()?,
                    album: self.option(Self::text)?,
                    album_artist: self.option(Self::text)?,
                    album_artist_sort_name: self.option(Self::text)?,
                    track_number,
                    disc_number,
                    year,
                    cover: self.option(Self::cover)?,
                    lyrics: self.option(Self::text)?,
                    timed_lyrics: self.option(|decoder| decode_timed_lyrics(decoder.bytes()?))?,
                    loudness: self.option(Self::loudness)?,
                })
            }
            kind::RECORD_DUEL => OperationKind::RecordDuel {
                left: self.track()?,
                right: self.track()?,
                outcome: match self.u8()? {
                    0 => DuelOutcome::Left,
                    1 => DuelOutcome::Right,
                    2 => DuelOutcome::Draw,
                    tag => {
                        return Err(DecodeError::UnknownTag {
                            what: "duel outcome",
                            tag,
                        });
                    }
                },
            },
            kind::SET_TRACK_FIELD => {
                let track = self.track()?;
                let value = match field_from_tag(self.u8()?)? {
                    TrackField::Title => TrackValue::Title(self.text()?),
                    TrackField::Artists => TrackValue::Artists(self.artists()?),
                    TrackField::Album => TrackValue::Album(self.option(Self::text)?),
                    TrackField::AlbumArtist => TrackValue::AlbumArtist(self.option(Self::text)?),
                    TrackField::AlbumArtistSortName => {
                        TrackValue::AlbumArtistSortName(self.option(Self::text)?)
                    }
                    TrackField::TrackNumber => TrackValue::TrackNumber(self.option(Self::u32)?),
                    TrackField::DiscNumber => TrackValue::DiscNumber(self.option(Self::u32)?),
                    TrackField::Year => TrackValue::Year(self.option(Self::u32)?),
                    TrackField::Cover => TrackValue::Cover(self.option(Self::cover)?),
                    TrackField::Loudness => TrackValue::Loudness(self.option(Self::loudness)?),
                };
                OperationKind::SetTrackField { track, value }
            }
            kind::DELETE_TRACK => OperationKind::DeleteTrack {
                tracks: self.tracks()?,
            },
            kind::RECORD_PLAY => OperationKind::RecordPlay {
                track: self.track()?,
                seconds: self.u32()?,
            },
            kind::REGISTER_TAG => OperationKind::RegisterTag {
                name: self.text()?,
                image: self.cover()?,
            },
            kind::DELETE_TAG => OperationKind::DeleteTag { tag: self.tag()? },
            kind::SET_TAG_FIELD => {
                let tag = self.tag()?;
                let value = match self.u8()? {
                    0 => TagValue::Name(self.text()?),
                    1 => TagValue::Description(self.option(Self::text)?),
                    2 => TagValue::Image(self.cover()?),
                    tag => {
                        return Err(DecodeError::UnknownTag {
                            what: "tag field",
                            tag,
                        });
                    }
                };
                OperationKind::SetTagField { tag, value }
            }
            kind::SET_ARTIST_FIELD => {
                let artist = ArtistId(self.text()?);
                let value = match self.u8()? {
                    0 => ArtistValue::Image(self.option(Self::cover)?),
                    1 => ArtistValue::Banner(self.option(Self::cover)?),
                    tag => {
                        return Err(DecodeError::UnknownTag {
                            what: "artist field",
                            tag,
                        });
                    }
                };
                OperationKind::SetArtistField { artist, value }
            }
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
            kind::ADD_TAG_TO_TRACK => OperationKind::AddTagToTrack {
                tag: self.tag()?,
                entries: self.tag_entries()?,
            },
            kind::MOVE_TRACK_IN_TAG => OperationKind::MoveTrackInTag {
                track: self.track()?,
                tag: self.tag()?,
                position: self.position()?,
            },
            kind::REMOVE_TAG_FROM_TRACK => OperationKind::RemoveTagFromTrack {
                tag: self.tag()?,
                tracks: self.tracks()?,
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
            kind::ACQUIRED_FILES => OperationKind::AcquiredFiles {
                blobs: self.blobs()?,
            },
            kind::RELEASED_FILES => OperationKind::ReleasedFiles {
                blobs: self.blobs()?,
            },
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
