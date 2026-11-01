#![allow(dead_code)]

use tape_catalog_model::Replica;
use tape_core::ops::{
    BlobId, DeviceId, NewTrack, Operation, OperationKind, TagId, Timestamp, TrackId,
};

pub const LAPTOP: DeviceId = DeviceId(0x1a);
pub const PHONE: DeviceId = DeviceId(0x2b);
pub const TABLET: DeviceId = DeviceId(0x3c);

pub fn new_track(title: &str, blob: u8) -> OperationKind {
    OperationKind::RegisterTrack(NewTrack {
        blob: BlobId([blob; 32]),
        size: 1000 + u64::from(blob),
        duration_seconds: Some(180),
        title: title.into(),
        artist: "Band".into(),
        album: Some("Album".into()),
        album_artist: None,
        track_number: None,
        disc_number: None,
        year: Some(2000),
    })
}

/// Write one user action; returns the operation (not the Observed before it).
pub fn write(replica: &mut Replica, wall_ms: u64, kind: OperationKind) -> Operation {
    let written = replica
        .write(Timestamp(wall_ms), kind)
        .expect("the action applies");
    written.last().cloned().expect("at least one operation")
}

pub fn register_track(replica: &mut Replica, wall_ms: u64, title: &str, blob: u8) -> TrackId {
    TrackId(write(replica, wall_ms, new_track(title, blob)).id)
}

pub fn register_tag(replica: &mut Replica, wall_ms: u64, name: &str) -> TagId {
    TagId(
        write(
            replica,
            wall_ms,
            OperationKind::RegisterTag { name: name.into() },
        )
        .id,
    )
}

/// Deliver everything `from` has and `to` lacks, in `from`'s log order.
pub fn sync(from: &Replica, to: &mut Replica) {
    for operation in from.missing_for(to.applied()) {
        to.receive(&operation).expect("operations from a log apply");
    }
}

pub fn sync_both(a: &mut Replica, b: &mut Replica) {
    sync(a, b);
    sync(b, a);
}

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
