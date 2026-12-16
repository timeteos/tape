//! Random histories for tests: devices act and sync in random causal
//! orders, with skewed clocks. Deterministic for a seed.

use std::collections::BTreeMap;

use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics};
use tape_core::ops::{
    ArtistValue, BlobId, Cover, DeviceId, DeviceKey, DevicePlatform, DiscoverySecret,
    MAX_TRACK_ARTISTS, NewTrack, Operation, OperationKind, PlaySource, Readiness, TagValue,
    Timestamp, TrackArtist, TrackArtists, TrackId, TrackValue, readiness,
};

use tape_core::{DuelOutcome, Loudness};

use crate::{Library, Replica};

/// SplitMix64: small, deterministic, good enough to explore histories.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    pub fn chance(&mut self, probability: f64) -> bool {
        (self.next_u64() as f64 / u64::MAX as f64) < probability
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            None
        } else {
            Some(&items[self.below(items.len())])
        }
    }
}

pub const DEVICES: usize = 4;
pub const STEPS: usize = 150;
/// Audio files that imports and file reports draw from.
const BLOBS: usize = 6;
const TAG_NAMES: [&str; 3] = ["jazz", "rock", "chill"];
const DEVICE_NAMES: [&str; 3] = ["Laptop", "Phone", "Tablet"];

/// A small pool of keys, so that a key sometimes has two memberships.
fn device_key(n: u8) -> DeviceKey {
    let mut key = [n; 33];
    key[0] = 0x02;
    DeviceKey(key)
}

/// A history being generated.
pub struct Sim {
    pub rng: Rng,
    pub replicas: Vec<Replica>,
    /// Each device's clock error, in ms.
    skew: Vec<i64>,
    now: u64,
    /// How many operations of each kind were written.
    pub written: BTreeMap<&'static str, usize>,
}

pub fn kind_name(kind: &OperationKind) -> &'static str {
    match kind {
        OperationKind::Observed { .. } => "Observed",
        OperationKind::RegisterTrack(_) => "RegisterTrack",
        OperationKind::SetTrackField { .. } => "SetTrackField",
        OperationKind::DeleteTrack { .. } => "DeleteTrack",
        OperationKind::RecordPlay { .. } => "RecordPlay",
        OperationKind::RecordPlayIntent { .. } => "RecordPlayIntent",
        OperationKind::SetArtistField { .. } => "SetArtistField",
        OperationKind::RegisterTag { .. } => "RegisterTag",
        OperationKind::SetTagField { .. } => "SetTagField",
        OperationKind::DeleteTag { .. } => "DeleteTag",
        OperationKind::AddTagToTrack { .. } => "AddTagToTrack",
        OperationKind::MoveTrackInTag { .. } => "MoveTrackInTag",
        OperationKind::RemoveTagFromTrack { .. } => "RemoveTagFromTrack",
        OperationKind::AddDevice { .. } => "AddDevice",
        OperationKind::DescribeDevice { .. } => "DescribeDevice",
        OperationKind::RemoveDevice { .. } => "RemoveDevice",
        OperationKind::InitializeDiscoverySecret { .. } => "InitializeDiscoverySecret",
        OperationKind::AcquiredFiles { .. } => "AcquiredFiles",
        OperationKind::ReleasedFiles { .. } => "ReleasedFiles",
        OperationKind::RecordDuel { .. } => "RecordDuel",
    }
}

/// One to three tracks from `pool`, as a canonical track list.
fn track_list(rng: &mut Rng, pool: &[TrackId]) -> Option<Vec<TrackId>> {
    if pool.is_empty() {
        return None;
    }
    let mut picked: Vec<TrackId> = (0..=rng.below(3))
        .filter_map(|_| rng.pick(pool).copied())
        .collect();
    picked.sort();
    picked.dedup();
    Some(picked)
}

/// One to three of the simulation's blobs, as a canonical file list.
fn file_list(rng: &mut Rng) -> Vec<BlobId> {
    let mut blobs: Vec<BlobId> = (0..=rng.below(3))
        .map(|_| BlobId([rng.below(BLOBS) as u8; 32]))
        .collect();
    blobs.sort();
    blobs.dedup();
    blobs
}

impl Sim {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let replicas = (0..DEVICES)
            .map(|i| Replica::new(DeviceId(0x100 + i as u64)))
            .collect();
        let skew = (0..DEVICES)
            .map(|_| rng.below(10_001) as i64 - 5_000)
            .collect();
        Self {
            rng,
            replicas,
            skew,
            now: 1_000_000,
            written: BTreeMap::new(),
        }
    }

    /// A random user action that makes sense on this device's library.
    fn random_action(&mut self, device: usize) -> Option<OperationKind> {
        let snapshot = self.replicas[device].snapshot();
        let tracks: Vec<_> = snapshot.tracks.keys().copied().collect();
        let tags: Vec<_> = snapshot.tags.keys().copied().collect();
        let own = self.replicas[device].device();
        let devices: Vec<_> = snapshot.devices.keys().copied().collect();
        let tagged: Vec<_> = snapshot
            .tracks
            .iter()
            .flat_map(|(track, view)| view.tags.iter().map(move |tag| (*track, *tag)))
            .collect();
        let rng = &mut self.rng;
        let kind = match rng.below(100) {
            0..=11 => {
                let mut kind = new_track(rng.below(BLOBS) as u8);
                if let OperationKind::RegisterTrack(track) = &mut kind {
                    track.artists = random_artists(rng);
                    if rng.chance(0.5) {
                        track.cover = Some(tape_core::ops::Cover {
                            blob: BlobId([100 + rng.below(3) as u8; 32]),
                            size: 500,
                        });
                    }
                }
                kind
            }
            12..=19 => OperationKind::RegisterTag {
                name: rng.pick(&TAG_NAMES)?.to_string(),
                image: tape_core::ops::Cover {
                    blob: BlobId([100 + rng.below(3) as u8; 32]),
                    size: 500,
                },
            },
            20..=31 => {
                let track = *rng.pick(&tracks)?;
                let value = match rng.below(8) {
                    0 => TrackValue::Title(format!("Title {}", rng.below(4))),
                    1 | 4 => TrackValue::Artists(random_artists(rng)),
                    2 => TrackValue::Album(Some(format!("Album {}", rng.below(3)))),
                    3 => TrackValue::AlbumArtist(Some(format!("Artist {}", rng.below(3)))),
                    5 => TrackValue::AlbumArtistSortName(Some(format!("Sort {}", rng.below(3)))),
                    _ => TrackValue::Year(Some(1990 + rng.below(5) as u32)),
                };
                OperationKind::SetTrackField { track, value }
            }
            32..=35 => {
                let track = *rng.pick(&tracks)?;
                let value = match rng.below(8) {
                    0 => TrackValue::Album(None),
                    1 => TrackValue::AlbumArtist(None),
                    2 => TrackValue::Artists(TrackArtists::default()),
                    3 => TrackValue::AlbumArtistSortName(None),
                    4 => TrackValue::TrackNumber(None),
                    5 => TrackValue::DiscNumber(None),
                    6 => TrackValue::Year(None),
                    _ => TrackValue::Cover(None),
                };
                OperationKind::SetTrackField { track, value }
            }
            36..=39 => OperationKind::SetTrackField {
                track: *rng.pick(&tracks)?,
                value: TrackValue::Cover(Some(Cover {
                    blob: BlobId([100 + rng.below(3) as u8; 32]),
                    size: 500,
                })),
            },
            40..=42 => OperationKind::DeleteTrack {
                tracks: track_list(rng, &tracks)?,
            },
            43..=53 => {
                let track = *rng.pick(&tracks)?;
                let seconds = if rng.chance(0.1) {
                    0
                } else {
                    1 + rng.below(300) as u32
                };
                OperationKind::RecordPlay { track, seconds }
            }
            54 => {
                let artist = tape_core::ArtistId(format!("artist:Artist {}", rng.below(4)));
                let cover = rng.chance(0.7).then(|| Cover {
                    blob: BlobId([100 + rng.below(3) as u8; 32]),
                    size: 500,
                });
                let value = if rng.chance(0.5) {
                    ArtistValue::Image(cover)
                } else {
                    ArtistValue::Banner(cover)
                };
                OperationKind::SetArtistField { artist, value }
            }
            // Ids that sometimes name a grouping of the generated tracks
            // and sometimes none. A tag is live here, and may be deleted
            // concurrently elsewhere.
            55 => OperationKind::RecordPlayIntent {
                source: match rng.below(3) {
                    0 => PlaySource::Album(
                        format!("Artist {}\0Album {}", rng.below(4), rng.below(4)).into(),
                    ),
                    1 => PlaySource::Artist(format!("artist:Artist {}", rng.below(4)).into()),
                    _ => PlaySource::Tag(*rng.pick(&tags)?),
                },
            },
            56..=62 => OperationKind::SetTagField {
                tag: *rng.pick(&tags)?,
                value: match rng.below(4) {
                    0 => TagValue::Name(rng.pick(&TAG_NAMES)?.to_string()),
                    1 => TagValue::Description(Some(format!("Description {}", rng.below(3)))),
                    2 => TagValue::Description(None),
                    _ => TagValue::Image(Cover {
                        blob: BlobId([100 + rng.below(3) as u8; 32]),
                        size: 500,
                    }),
                },
            },
            63..=65 => OperationKind::DeleteTag {
                tag: *rng.pick(&tags)?,
            },
            66..=74 => {
                let tag = *rng.pick(&tags)?;
                let picked = track_list(rng, &tracks)?;
                let positions = tape_core::ops::Position::spread(None, None, 4).unwrap();
                let entries = picked
                    .into_iter()
                    .map(|track| (track, positions[rng.below(4)].clone()))
                    .collect();
                OperationKind::AddTagToTrack { tag, entries }
            }
            75..=79 => OperationKind::MoveTrackInTag {
                track: *rng.pick(&tracks)?,
                tag: *rng.pick(&tags)?,
                position: tape_core::ops::Position::spread(None, None, 4).unwrap()[rng.below(4)]
                    .clone(),
            },
            // A small pool of ids and keys: the same membership is
            // sometimes added twice (the joiner and the member that paired
            // it), a key sometimes comes back under a new id.
            80..=81 => {
                let n = rng.below(6) as u8;
                let device = if n < 3 {
                    own
                } else if n == 3 {
                    // Another replica's own id: it collides with that
                    // replica's `DescribeDevice`.
                    DeviceId(0x100 + rng.below(DEVICES) as u64)
                } else {
                    DeviceId(0x900 + n as u64)
                };
                OperationKind::AddDevice {
                    device,
                    // One id, one key.
                    key: device_key(if device.0 < 0x900 {
                        device.0 as u8
                    } else {
                        n / 2
                    }),
                    name: rng.pick(&DEVICE_NAMES)?.to_string(),
                }
            }
            82 | 92 if snapshot.devices.contains_key(&own) => OperationKind::DescribeDevice {
                device: own,
                name: rng.pick(&DEVICE_NAMES)?.to_string(),
                platform: *rng.pick(&[
                    DevicePlatform::Linux,
                    DevicePlatform::Ios,
                    DevicePlatform::Android,
                ])?,
            },
            82 | 92 => return None,
            // Several authors measure the same track, to different values,
            // or decide duels concurrently.
            91 => {
                let track = *rng.pick(&tracks)?;
                let value = match rng.below(8) {
                    0..=2 => TrackValue::Loudness(Some(Loudness::from_hundredths(
                        -2000 - rng.below(500) as i16,
                    ))),
                    3 => TrackValue::Loudness(None),
                    _ => {
                        let right = *rng.pick(&tracks)?;
                        if right == track {
                            return None;
                        }
                        return Some(OperationKind::RecordDuel {
                            left: track,
                            right,
                            outcome: *rng.pick(&[
                                DuelOutcome::Left,
                                DuelOutcome::Right,
                                DuelOutcome::Draw,
                            ])?,
                        });
                    }
                };
                OperationKind::SetTrackField { track, value }
            }
            83 => OperationKind::RemoveDevice {
                // Not its own: a device that left no longer describes itself.
                device: *rng
                    .pick(&devices.iter().filter(|&&d| d != own).collect::<Vec<_>>())?
                    .to_owned(),
            },
            84 => OperationKind::InitializeDiscoverySecret {
                secret: DiscoverySecret([rng.below(4) as u8; 32]),
            },
            // The same blobs as the imports, so that reports and tracks
            // meet in either order. A release may target a blob the author
            // never reported: it changes nothing.
            85..=88 => OperationKind::AcquiredFiles {
                blobs: file_list(rng),
            },
            89..=90 => OperationKind::ReleasedFiles {
                blobs: file_list(rng),
            },
            _ => {
                let (_, tag) = *rng.pick(&tagged)?;
                let pool: Vec<_> = tagged
                    .iter()
                    .filter(|(_, t)| *t == tag)
                    .map(|(track, _)| *track)
                    .collect();
                OperationKind::RemoveTagFromTrack {
                    tag,
                    tracks: track_list(rng, &pool)?,
                }
            }
        };
        Some(kind)
    }

    fn act(&mut self, device: usize) {
        let Some(kind) = self.random_action(device) else {
            return;
        };
        let wall = Timestamp(self.now.saturating_add_signed(self.skew[device]));
        let written = self.replicas[device]
            .write(wall, kind)
            .unwrap_or_else(|error| panic!("device {device} could not write: {error:?}"));
        for operation in &written {
            *self.written.entry(kind_name(&operation.kind)).or_default() += 1;
        }
    }

    /// Deliver up to `limit` of the operations `to` is missing from `from`,
    /// in a random causal order.
    pub fn deliver(&mut self, from: usize, to: usize, limit: usize) {
        let mut pending = self.replicas[from].missing_for(self.replicas[to].applied());
        for _ in 0..limit {
            let applied = self.replicas[to].applied();
            let ready: Vec<usize> = (0..pending.len())
                .filter(|i| readiness(applied, &pending[*i]) == Readiness::Ready)
                .collect();
            let Some(&index) = self.rng.pick(&ready) else {
                break;
            };
            let operation = pending.swap_remove(index);
            self.replicas[to]
                .receive(&operation)
                .unwrap_or_else(|error| panic!("delivery to {to} failed: {error}"));
        }
    }

    /// Random actions and partial syncs.
    pub fn run(&mut self) {
        for _ in 0..STEPS {
            self.now += self.rng.below(200) as u64;
            let device = self.rng.below(DEVICES);
            if self.rng.chance(0.7) {
                self.act(device);
            } else {
                let other = (device + 1 + self.rng.below(DEVICES - 1)) % DEVICES;
                let limit = 1 + self.rng.below(30);
                self.deliver(device, other, limit);
            }
        }
    }

    /// Deliver everything to everyone.
    pub fn sync_everyone(&mut self) {
        for _ in 0..DEVICES {
            for from in 0..DEVICES {
                for to in 0..DEVICES {
                    if from != to {
                        self.deliver(from, to, usize::MAX);
                    }
                }
            }
        }
    }
}

/// Apply `operations` to an empty library in a random causal order.
pub fn replay(rng: &mut Rng, operations: &[Operation]) -> Library {
    let mut library = Library::new();
    let mut pending = operations.to_vec();
    while !pending.is_empty() {
        let ready: Vec<usize> = (0..pending.len())
            .filter(|i| readiness(library.applied(), &pending[*i]) == Readiness::Ready)
            .collect();
        let index = *rng
            .pick(&ready)
            .expect("a causal log always has a ready operation");
        let operation = pending.swap_remove(index);
        library
            .apply(&operation)
            .expect("replayed operations apply");
    }
    library
}

/// Distinct names the artists of tracks are drawn from, so that tracks share
/// artists. The first ones are also the album artists the actions draw.
const ARTIST_NAMES: usize = 10;

/// 0 to 8 distinct artists, a quarter of them with a sort name.
fn random_artists(rng: &mut Rng) -> TrackArtists {
    let count = match rng.below(10) {
        0 => 0,
        1..=4 => 1,
        5..=6 => 2,
        7 => 3,
        _ => rng.below(MAX_TRACK_ARTISTS + 1),
    };
    let mut artists: Vec<TrackArtist> = Vec::new();
    while artists.len() < count {
        let name = format!("Artist {}", rng.below(ARTIST_NAMES));
        if artists.iter().all(|artist| artist.name != name) {
            artists.push(TrackArtist {
                name,
                sort_name: rng.chance(0.25).then(|| format!("Sort {}", rng.below(3))),
            });
        }
    }
    TrackArtists::new(artists).expect("distinct names within the limits")
}

/// A track import whose file is one of a few, so that the same file gets
/// imported several times.
pub fn new_track(blob: u8) -> OperationKind {
    OperationKind::RegisterTrack(NewTrack {
        blob: BlobId([blob; 32]),
        size: 1000 + u64::from(blob),
        duration_seconds: 180,
        title: "Song".into(),
        artists: TrackArtists::one("Band"),
        album: Some("Album".into()),
        album_artist: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: Some(2000),
        lyrics: (blob & 1 != 0).then(|| format!("Verse {blob}\nRefrain")),
        timed_lyrics: (blob & 2 != 0).then(|| TimedLyrics {
            unit: if blob & 4 == 0 {
                LyricTimeUnit::Milliseconds
            } else {
                LyricTimeUnit::MpegFrames
            },
            cues: vec![LyricCue {
                timestamp: u32::from(blob),
                text: format!("Verse {blob}"),
            }],
        }),
        cover: None,
        // Some files carry their loudness in their tags.
        loudness: (blob & 8 != 0).then(|| Loudness::from_hundredths(-900 - i16::from(blob))),
    })
}
