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
        duration_seconds: 180,
        title: title.into(),
        artist: "Band".into(),
        album: Some("Album".into()),
        album_artist: None,
        artist_sort_name: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: Some(2000),
        lyrics: None,
        timed_lyrics: None,
        cover: None,
        loudness: None,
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
            OperationKind::RegisterTag {
                name: name.into(),
                image: tape_core::ops::Cover {
                    blob: tape_core::BlobId([5; 32]),
                    size: 77,
                },
            },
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
