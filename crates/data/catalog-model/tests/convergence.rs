//! Random histories: devices act and sync in random orders, then must all
//! show the same library. Replay one seed with `MODEL_SEED=<n>`.
//!
//! Two properties are checked for every seed:
//! - after everyone has synced with everyone, all snapshots are equal;
//! - applying the final set of operations to an empty library, in several
//!   random causal orders, always gives that same snapshot.

mod common;

use std::collections::BTreeMap;

use common::{Rng, new_track};
use tape_catalog_model::{Library, Replica, Snapshot};
use tape_core::ops::{
    BlobId, DeviceId, Operation, OperationKind, Readiness, Timestamp, TrackField, TrackValue,
    readiness,
};

const DEVICES: usize = 4;
const STEPS: usize = 150;
const SEEDS: u64 = 300;
const TAG_NAMES: [&str; 3] = ["jazz", "rock", "chill"];

struct Sim {
    rng: Rng,
    replicas: Vec<Replica>,
    /// Each device's clock error, in ms.
    skew: Vec<i64>,
    now: u64,
    written: BTreeMap<&'static str, usize>,
}

fn kind_name(kind: &OperationKind) -> &'static str {
    match kind {
        OperationKind::Observed { .. } => "Observed",
        OperationKind::RegisterTrack(_) => "RegisterTrack",
        OperationKind::SetTrackField { .. } => "SetTrackField",
        OperationKind::ClearTrackField { .. } => "ClearTrackField",
        OperationKind::SetCoverArt { .. } => "SetCoverArt",
        OperationKind::DeleteTrack { .. } => "DeleteTrack",
        OperationKind::RecordListen { .. } => "RecordListen",
        OperationKind::RecordListeningTime { .. } => "RecordListeningTime",
        OperationKind::RegisterTag { .. } => "RegisterTag",
        OperationKind::RenameTag { .. } => "RenameTag",
        OperationKind::DeleteTag { .. } => "DeleteTag",
        OperationKind::AddTagToTrack { .. } => "AddTagToTrack",
        OperationKind::RemoveTagFromTrack { .. } => "RemoveTagFromTrack",
    }
}

impl Sim {
    fn new(seed: u64) -> Self {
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
        let tagged: Vec<_> = snapshot
            .tracks
            .iter()
            .flat_map(|(track, view)| view.tags.iter().map(move |tag| (*track, *tag)))
            .collect();
        let rng = &mut self.rng;
        let kind = match rng.below(100) {
            0..=11 => new_track("Song", rng.below(6) as u8),
            12..=19 => OperationKind::RegisterTag {
                name: rng.pick(&TAG_NAMES)?.to_string(),
            },
            20..=31 => {
                let track = *rng.pick(&tracks)?;
                let value = match rng.below(5) {
                    0 => TrackValue::Title(format!("Title {}", rng.below(4))),
                    1 => TrackValue::Artist(format!("Artist {}", rng.below(3))),
                    2 => TrackValue::Album(format!("Album {}", rng.below(3))),
                    3 => TrackValue::AlbumArtist(format!("Artist {}", rng.below(3))),
                    _ => TrackValue::Year(1990 + rng.below(5) as u32),
                };
                OperationKind::SetTrackField { track, value }
            }
            32..=35 => OperationKind::ClearTrackField {
                track: *rng.pick(&tracks)?,
                field: *rng.pick(&[
                    TrackField::Album,
                    TrackField::AlbumArtist,
                    TrackField::TrackNumber,
                    TrackField::DiscNumber,
                    TrackField::Year,
                ])?,
            },
            36..=39 => OperationKind::SetCoverArt {
                track: *rng.pick(&tracks)?,
                blob: BlobId([100 + rng.below(3) as u8; 32]),
                size: 500,
            },
            40..=42 => OperationKind::DeleteTrack {
                track: *rng.pick(&tracks)?,
            },
            43..=50 => OperationKind::RecordListen {
                track: *rng.pick(&tracks)?,
                count: 1 + rng.below(2) as u32,
            },
            51..=54 => OperationKind::RecordListeningTime {
                track: *rng.pick(&tracks)?,
                seconds: rng.below(300) as u32,
            },
            55..=62 => OperationKind::RenameTag {
                tag: *rng.pick(&tags)?,
                name: rng.pick(&TAG_NAMES)?.to_string(),
            },
            63..=65 => OperationKind::DeleteTag {
                tag: *rng.pick(&tags)?,
            },
            66..=84 => OperationKind::AddTagToTrack {
                track: *rng.pick(&tracks)?,
                tag: *rng.pick(&tags)?,
            },
            _ => {
                let (track, tag) = *rng.pick(&tagged)?;
                OperationKind::RemoveTagFromTrack { track, tag }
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
    fn deliver(&mut self, from: usize, to: usize, limit: usize) {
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

    fn run(&mut self) {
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

    fn sync_everyone(&mut self) {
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
fn replay(rng: &mut Rng, operations: &[Operation]) -> Snapshot {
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
    library.snapshot()
}

fn check_seed(seed: u64) -> BTreeMap<&'static str, usize> {
    let mut sim = Sim::new(seed);
    sim.run();
    sim.sync_everyone();

    let reference = sim.replicas[0].snapshot();
    for (i, replica) in sim.replicas.iter().enumerate() {
        assert_eq!(
            replica.applied(),
            sim.replicas[0].applied(),
            "seed {seed}: device {i} did not receive everything"
        );
        assert_eq!(
            replica.snapshot(),
            reference,
            "seed {seed}: device {i} diverged"
        );
    }
    let log = sim.replicas[0].log().to_vec();
    for round in 0..3 {
        assert_eq!(
            replay(&mut sim.rng, &log),
            reference,
            "seed {seed}: replay {round} in another causal order diverged"
        );
    }
    sim.written
}

#[test]
fn every_device_converges_on_random_histories() {
    if let Some(seed) = std::env::var("MODEL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        check_seed(seed);
        return;
    }
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    for seed in 0..SEEDS {
        for (kind, count) in check_seed(seed) {
            *totals.entry(kind).or_default() += count;
        }
    }
    // Every kind of operation was exercised, or the test proves little.
    for kind in [
        "Observed",
        "RegisterTrack",
        "SetTrackField",
        "ClearTrackField",
        "SetCoverArt",
        "DeleteTrack",
        "RecordListen",
        "RecordListeningTime",
        "RegisterTag",
        "RenameTag",
        "DeleteTag",
        "AddTagToTrack",
        "RemoveTagFromTrack",
    ] {
        assert!(
            totals.get(kind).copied().unwrap_or(0) > 50,
            "{kind} was rarely written: {totals:?}"
        );
    }
}
