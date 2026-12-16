use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tape_core::ops::{
    ArtistValue, Bases, BlobId, Clock, DeviceId, DeviceKey, DevicePlatform, DiscoverySecret,
    InvalidOperation, OpId, Operation, OperationKind, PlaySource, Position, Readiness, TagId,
    TagValue, TrackArtists, TrackId, TrackValue, Version, readiness,
};
use tape_core::{DuelOutcome, Loudness};

use crate::snapshot::{self, Snapshot};

/// A value under last-writer-wins: replaced only by a higher version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lww<T> {
    pub(crate) value: T,
    pub(crate) version: Version,
}

impl<T> Lww<T> {
    fn new(value: T, version: Version) -> Self {
        Self { value, version }
    }

    fn set(&mut self, value: T, version: Version) {
        if version > self.version {
            self.value = value;
            self.version = version;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrackState {
    pub(crate) blob: BlobId,
    pub(crate) size: u64,
    pub(crate) duration_seconds: u32,
    pub(crate) listen_count: u64,
    pub(crate) title: Lww<String>,
    pub(crate) artists: Lww<TrackArtists>,
    pub(crate) album: Lww<Option<String>>,
    pub(crate) album_artist: Lww<Option<String>>,
    pub(crate) album_artist_sort_name: Lww<Option<String>>,
    pub(crate) lyrics: Option<String>,
    pub(crate) timed_lyrics: Option<tape_core::lyrics::TimedLyrics>,
    pub(crate) track_number: Lww<Option<u32>>,
    pub(crate) disc_number: Lww<Option<u32>>,
    pub(crate) year: Lww<Option<u32>>,
    pub(crate) cover: Lww<Option<(BlobId, u64)>>,
    /// `None`: never set nor cleared (`loudness_v` empty).
    pub(crate) loudness: Option<Lww<Option<Loudness>>>,
}

/// One `RecordPlay` operation: one listen, with whole seconds heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Play {
    pub track: TrackId,
    pub device: DeviceId,
    pub at_ms: u64,
    pub seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TagState {
    pub(crate) name: Lww<String>,
    pub(crate) description: Lww<Option<String>>,
    pub(crate) image: Lww<(BlobId, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceState {
    pub(crate) key: DeviceKey,
    pub(crate) description: Lww<(String, Option<DevicePlatform>)>,
}

/// The outcome of a successful [`Library::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Applied,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// Something the operation depends on is not applied yet.
    Missing(OpId),
    Invalid(OpId, InvalidOperation),
    /// The operation targets a track that was never registered here. Causal
    /// delivery makes this impossible for an operation written by [`Author`]
    /// on a replica that had the track.
    ///
    /// [`Author`]: tape_core::ops::Author
    UnknownTrack(OpId, TrackId),
    UnknownTag(OpId, TagId),
    UnknownDevice(OpId, DeviceId),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(id) => write!(f, "{id}: dependencies not applied"),
            Self::Invalid(id, error) => write!(f, "{id}: {error}"),
            Self::UnknownTrack(id, track) => write!(f, "{id}: unknown track {}", track.0),
            Self::UnknownTag(id, tag) => write!(f, "{id}: unknown tag {}", tag.0),
            Self::UnknownDevice(id, device) => write!(f, "{id}: unknown device {device}"),
        }
    }
}

impl std::error::Error for ApplyError {}

/// A library: the result of applying a set of operations.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub(crate) duels: BTreeMap<(Version, u32), (TrackId, TrackId, DuelOutcome)>,
    pub(crate) positions: BTreeMap<(TagId, TrackId), (Position, Version)>,
    applied: Clock,
    bases: Bases,
    pub(crate) tracks: BTreeMap<TrackId, TrackState>,
    deleted_tracks: BTreeSet<TrackId>,
    pub(crate) tags: BTreeMap<TagId, TagState>,
    deleted_tags: BTreeSet<TagId>,
    /// For each tagged `(track, tag)`: the sequence of each device's latest
    /// addition. The track carries the tag while this is not empty.
    pub(crate) tag_adds: BTreeMap<(TrackId, TagId), BTreeMap<DeviceId, u32>>,
    /// Members: the devices that may sync this library.
    pub(crate) devices: BTreeMap<DeviceId, DeviceState>,
    removed_devices: BTreeSet<DeviceId>,
    pub(crate) discovery_secret: Option<Lww<DiscoverySecret>>,
    /// The devices that reported having each audio file. No target check:
    /// rows stay for deleted tracks and removed devices.
    pub(crate) remote_storage: BTreeSet<(BlobId, DeviceId)>,
    /// Artist pictures by artist id, never removed.
    pub(crate) artist_images: BTreeMap<String, Lww<Option<tape_core::ops::Cover>>>,
    pub(crate) artist_banners: BTreeMap<String, Lww<Option<tape_core::ops::Cover>>>,
    /// `(kind, id)` to the latest play intent: kind is "album", "artist" or
    /// "tag", id the browsing id or the tag id as text.
    pub(crate) play_intents: BTreeMap<(&'static str, String), u64>,
    /// Listens and listening time, keyed by the recording operation.
    pub(crate) plays: BTreeMap<OpId, Play>,
}

/// What an operation targets, once deletions are taken into account.
enum Target {
    Live,
    Deleted,
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every operation applied so far.
    pub fn applied(&self) -> &Clock {
        &self.applied
    }

    /// The devices that reported having `blob`, removed ones included.
    pub fn holders(&self, blob: BlobId) -> BTreeSet<DeviceId> {
        self.remote_storage
            .iter()
            .filter(|(held, _)| *held == blob)
            .map(|(_, device)| *device)
            .collect()
    }

    /// Every `(blob, device)` report.
    pub fn remote_storage(&self) -> &BTreeSet<(BlobId, DeviceId)> {
        &self.remote_storage
    }

    /// Whether `device` reported having the file of `track`. (Whether a
    /// copy's own device has it, `tracks.on_device`, is the device storage's
    /// business, not the log's.) `None` if the track is not live.
    pub fn is_local(&self, track: TrackId, device: DeviceId) -> Option<bool> {
        let track = self.tracks.get(&track)?;
        Some(self.remote_storage.contains(&(track.blob, device)))
    }

    pub fn snapshot(&self) -> Snapshot {
        snapshot::build(self)
    }

    /// Apply one operation. It must be causally ready; see
    /// [`tape_core::ops::readiness`]. On error nothing changes.
    pub fn apply(&mut self, operation: &Operation) -> Result<Applied, ApplyError> {
        let id = operation.id;
        match readiness(&self.applied, operation) {
            Readiness::Duplicate => return Ok(Applied::Duplicate),
            Readiness::Missing => return Err(ApplyError::Missing(id)),
            Readiness::Invalid(error) => return Err(ApplyError::Invalid(id, error)),
            Readiness::Ready => {}
        }
        self.check_targets(operation)?;
        self.project(operation);
        self.applied.observe(id);
        self.bases.record(operation);
        Ok(Applied::Applied)
    }

    fn track(&self, id: OpId, track: TrackId) -> Result<Target, ApplyError> {
        if self.tracks.contains_key(&track) {
            Ok(Target::Live)
        } else if self.deleted_tracks.contains(&track) {
            Ok(Target::Deleted)
        } else {
            Err(ApplyError::UnknownTrack(id, track))
        }
    }

    fn tag(&self, id: OpId, tag: TagId) -> Result<Target, ApplyError> {
        if self.tags.contains_key(&tag) {
            Ok(Target::Live)
        } else if self.deleted_tags.contains(&tag) {
            Ok(Target::Deleted)
        } else {
            Err(ApplyError::UnknownTag(id, tag))
        }
    }

    fn device(&self, id: OpId, device: DeviceId) -> Result<Target, ApplyError> {
        if self.devices.contains_key(&device) {
            Ok(Target::Live)
        } else if self.removed_devices.contains(&device) {
            Ok(Target::Deleted)
        } else {
            Err(ApplyError::UnknownDevice(id, device))
        }
    }

    fn check_targets(&self, operation: &Operation) -> Result<(), ApplyError> {
        let id = operation.id;
        match &operation.kind {
            OperationKind::Observed { .. }
            | OperationKind::RegisterTrack(_)
            | OperationKind::SetArtistField { .. }
            | OperationKind::RegisterTag { .. }
            | OperationKind::AddDevice { .. }
            | OperationKind::InitializeDiscoverySecret { .. }
            | OperationKind::AcquiredFiles { .. }
            | OperationKind::ReleasedFiles { .. }
            | OperationKind::RecordPlayIntent {
                source: PlaySource::Album(_) | PlaySource::Artist(_),
            } => {}
            OperationKind::RecordPlayIntent {
                source: PlaySource::Tag(tag),
            } => {
                self.tag(id, *tag)?;
            }
            OperationKind::DescribeDevice { device, .. }
            | OperationKind::RemoveDevice { device } => {
                self.device(id, *device)?;
            }
            OperationKind::RecordDuel { left, right, .. } => {
                self.track(id, *left)?;
                self.track(id, *right)?;
            }
            OperationKind::SetTrackField { track, .. }
            | OperationKind::RecordPlay { track, .. } => {
                self.track(id, *track)?;
            }
            OperationKind::DeleteTrack { tracks } => {
                for track in tracks {
                    self.track(id, *track)?;
                }
            }
            OperationKind::SetTagField { tag, .. } | OperationKind::DeleteTag { tag } => {
                self.tag(id, *tag)?;
            }
            OperationKind::AddTagToTrack { tag, entries } => {
                self.tag(id, *tag)?;
                for (track, _) in entries {
                    self.track(id, *track)?;
                }
            }
            OperationKind::MoveTrackInTag { track, tag, .. } => {
                self.track(id, *track)?;
                self.tag(id, *tag)?;
            }
            OperationKind::RemoveTagFromTrack { tag, tracks } => {
                self.tag(id, *tag)?;
                for track in tracks {
                    self.track(id, *track)?;
                }
            }
        }
        Ok(())
    }

    fn set_position(&mut self, tag: TagId, track: TrackId, position: &Position, version: Version) {
        if self.tracks.contains_key(&track)
            && self.tags.contains_key(&tag)
            && self
                .positions
                .get(&(tag, track))
                .is_none_or(|(_, v)| version > *v)
        {
            self.positions
                .insert((tag, track), (position.clone(), version));
        }
    }

    fn record_play(&mut self, operation: &Operation, track: TrackId, seconds: u32) {
        if let Some(state) = self.tracks.get_mut(&track) {
            state.listen_count += 1;
            let play = Play {
                track,
                device: operation.author(),
                at_ms: operation.timestamp.0,
                seconds,
            };
            self.plays.insert(operation.id, play);
        }
    }

    /// The rules of ADR 0001, one arm per operation kind.
    /// Targets exist (live or deleted): checked by `check_targets`.
    fn project(&mut self, operation: &Operation) {
        let version = operation.version();
        match &operation.kind {
            OperationKind::Observed { .. } => {}
            OperationKind::RegisterTrack(new) => {
                let track = TrackState {
                    blob: new.blob,
                    size: new.size,
                    duration_seconds: new.duration_seconds,
                    listen_count: 0,
                    title: Lww::new(new.title.clone(), version),
                    artists: Lww::new(new.artists.clone(), version),
                    album: Lww::new(new.album.clone(), version),
                    album_artist: Lww::new(new.album_artist.clone(), version),
                    album_artist_sort_name: Lww::new(new.album_artist_sort_name.clone(), version),
                    lyrics: new.lyrics.clone(),
                    timed_lyrics: new.timed_lyrics.clone(),
                    track_number: Lww::new(new.track_number, version),
                    disc_number: Lww::new(new.disc_number, version),
                    year: Lww::new(new.year, version),
                    cover: Lww::new(new.cover.map(|cover| (cover.blob, cover.size)), version),
                    // A tag's loudness has the registration's version; none:
                    // not measured.
                    loudness: new
                        .loudness
                        .map(|loudness| Lww::new(Some(loudness), version)),
                };
                self.tracks.insert(TrackId(operation.id), track);
            }
            OperationKind::RecordDuel {
                left,
                right,
                outcome,
            } => {
                self.duels
                    .insert((version, operation.id.sequence), (*left, *right, *outcome));
            }
            OperationKind::SetTrackField { track, value } => {
                if let Some(track) = self.tracks.get_mut(track) {
                    set_field(track, value, version);
                }
            }
            OperationKind::DeleteTrack { tracks } => {
                for track in tracks {
                    self.positions.retain(|(_, t), _| t != track);
                    self.tracks.remove(track);
                    self.deleted_tracks.insert(*track);
                    self.tag_adds.retain(|(tagged, _), _| tagged != track);
                    self.plays.retain(|_, play| play.track != *track);
                }
            }
            OperationKind::RecordPlay { track, seconds } => {
                self.record_play(operation, *track, *seconds);
            }
            OperationKind::SetArtistField { artist, value } => match value {
                ArtistValue::Image(image) => {
                    self.artist_images
                        .entry(artist.0.clone())
                        .and_modify(|current| current.set(*image, version))
                        .or_insert_with(|| Lww::new(*image, version));
                }
                ArtistValue::Banner(image) => {
                    self.artist_banners
                        .entry(artist.0.clone())
                        .and_modify(|current| current.set(*image, version))
                        .or_insert_with(|| Lww::new(*image, version));
                }
            },
            OperationKind::RecordPlayIntent { source } => {
                let key = match source {
                    PlaySource::Album(id) => ("album", id.0.clone()),
                    PlaySource::Artist(id) => ("artist", id.0.clone()),
                    PlaySource::Tag(tag) if self.tags.contains_key(tag) => ("tag", tag.0.to_text()),
                    PlaySource::Tag(_) => return,
                };
                let latest = self.play_intents.entry(key).or_default();
                *latest = (*latest).max(operation.timestamp.0);
            }
            OperationKind::RegisterTag { name, image } => {
                let tag = TagState {
                    name: Lww::new(name.clone(), version),
                    description: Lww::new(None, version),
                    image: Lww::new((image.blob, image.size), version),
                };
                self.tags.insert(TagId(operation.id), tag);
            }
            OperationKind::SetTagField { tag, value } => {
                if let Some(tag) = self.tags.get_mut(tag) {
                    match value {
                        TagValue::Name(name) => tag.name.set(name.clone(), version),
                        TagValue::Description(text) => tag.description.set(text.clone(), version),
                        TagValue::Image(cover) => tag.image.set((cover.blob, cover.size), version),
                    }
                }
            }
            OperationKind::DeleteTag { tag } => {
                self.positions.retain(|(t, _), _| t != tag);
                self.play_intents.remove(&("tag", tag.0.to_text()));
                self.tags.remove(tag);
                self.deleted_tags.insert(*tag);
                self.tag_adds.retain(|(_, tagged), _| tagged != tag);
            }
            OperationKind::AddDevice { device, key, name } => {
                if !self.removed_devices.contains(device) {
                    match self.devices.get_mut(device) {
                        Some(existing) if existing.description.value.1.is_none() => {
                            existing.description.set((name.clone(), None), version);
                        }
                        Some(_) => {}
                        None => {
                            let state = DeviceState {
                                key: *key,
                                description: Lww::new((name.clone(), None), version),
                            };
                            self.devices.insert(*device, state);
                        }
                    }
                }
            }
            OperationKind::DescribeDevice {
                device,
                name,
                platform,
            } => {
                if let Some(device) = self.devices.get_mut(device)
                    && (device.description.value.1.is_none()
                        || device.description.version < version)
                {
                    device.description = Lww::new((name.clone(), Some(*platform)), version);
                }
            }
            OperationKind::RemoveDevice { device } => {
                self.devices.remove(device);
                self.removed_devices.insert(*device);
            }
            OperationKind::InitializeDiscoverySecret { secret } => match &mut self.discovery_secret
            {
                Some(current) => {
                    if version < current.version {
                        *current = Lww::new(*secret, version);
                    }
                }
                None => self.discovery_secret = Some(Lww::new(*secret, version)),
            },
            OperationKind::AcquiredFiles { blobs } => {
                for blob in blobs {
                    self.remote_storage.insert((*blob, operation.author()));
                }
            }
            OperationKind::ReleasedFiles { blobs } => {
                for blob in blobs {
                    self.remote_storage.remove(&(*blob, operation.author()));
                }
            }
            OperationKind::AddTagToTrack { tag, entries } => {
                for (track, position) in entries {
                    self.set_position(*tag, *track, position, version);
                    if self.tracks.contains_key(track) && self.tags.contains_key(tag) {
                        let latest = self.tag_adds.entry((*track, *tag)).or_default();
                        let sequence = latest.entry(operation.author()).or_insert(0);
                        *sequence = (*sequence).max(operation.id.sequence);
                    }
                }
            }
            OperationKind::MoveTrackInTag {
                track,
                tag,
                position,
            } => self.set_position(*tag, *track, position, version),
            OperationKind::RemoveTagFromTrack { tag, tracks } => {
                let basis = self.bases.basis(operation);
                for track in tracks {
                    if let Some(latest) = self.tag_adds.get_mut(&(*track, *tag)) {
                        latest.retain(|device, sequence| {
                            !basis.contains(OpId::new(*device, *sequence))
                        });
                        if latest.is_empty() {
                            self.tag_adds.remove(&(*track, *tag));
                        }
                    }
                }
            }
        }
    }
}

fn set_field(track: &mut TrackState, value: &TrackValue, version: Version) {
    match value {
        TrackValue::Title(text) => track.title.set(text.clone(), version),
        TrackValue::Artists(artists) => track.artists.set(artists.clone(), version),
        TrackValue::Album(text) => track.album.set(text.clone(), version),
        TrackValue::AlbumArtist(text) => track.album_artist.set(text.clone(), version),
        TrackValue::AlbumArtistSortName(text) => {
            track.album_artist_sort_name.set(text.clone(), version)
        }
        TrackValue::TrackNumber(number) => track.track_number.set(*number, version),
        TrackValue::DiscNumber(number) => track.disc_number.set(*number, version),
        TrackValue::Year(number) => track.year.set(*number, version),
        TrackValue::Cover(cover) => track
            .cover
            .set(cover.map(|cover| (cover.blob, cover.size)), version),
        TrackValue::Loudness(loudness) => set_unversioned(&mut track.loudness, *loudness, version),
    }
}

/// A field that has no version until its first value: any version is above
/// none.
fn set_unversioned<T>(field: &mut Option<Lww<T>>, value: T, version: Version) {
    match field {
        Some(field) => field.set(value, version),
        None => *field = Some(Lww::new(value, version)),
    }
}
