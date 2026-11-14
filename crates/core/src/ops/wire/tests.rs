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
        OperationKind::InitializeDiscoverySecret {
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
        size(OperationKind::InitializeDiscoverySecret {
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
