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

fn tracks(count: usize) -> Vec<TrackId> {
    (1..=count as u32)
        .map(|sequence| TrackId(OpId::new(LAPTOP, sequence)))
        .collect()
}

/// `count` distinct artists, the first with a sort name.
fn artist_list(count: usize) -> TrackArtists {
    TrackArtists::new(
        (0..count)
            .map(|i| TrackArtist {
                name: format!("Artist {i}"),
                sort_name: (i == 0).then(|| "Artist, Zero".to_owned()),
            })
            .collect(),
    )
    .unwrap()
}

/// The largest valid list: eight artists, names and sort names filling
/// `2 * MAX_TEXT_BYTES` together.
fn max_artists() -> TrackArtists {
    let each = MAX_TEXT_BYTES / 8;
    TrackArtists::new(
        (0..8)
            .map(|i| TrackArtist {
                name: format!("{i}{}", "a".repeat(each - 1)),
                sort_name: Some("s".repeat(each)),
            })
            .collect(),
    )
    .unwrap()
}

fn every_kind() -> Vec<OperationKind> {
    let cover = Cover {
        blob: BlobId([9; 32]),
        size: 8192,
    };
    vec![
        OperationKind::RecordDuel {
            left: TRACK,
            right: TrackId(OpId::new(LAPTOP, 8)),
            outcome: DuelOutcome::Right,
        },
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Name("Jazz".into()),
        },
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description(Some("Late night é".into())),
        },
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description(None),
        },
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Image(cover),
        },
        OperationKind::SetArtistField {
            artist: crate::ArtistId("artist:Band".into()),
            value: ArtistValue::Image(Some(cover)),
        },
        OperationKind::SetArtistField {
            artist: crate::ArtistId("artist:Band".into()),
            value: ArtistValue::Image(None),
        },
        OperationKind::SetArtistField {
            artist: crate::ArtistId("artist:Band".into()),
            value: ArtistValue::Banner(Some(cover)),
        },
        OperationKind::SetArtistField {
            artist: crate::ArtistId("artist:Band".into()),
            value: ArtistValue::Banner(None),
        },
        OperationKind::RecordPlayIntent {
            source: PlaySource::Album(crate::AlbumId("Band\0Album".into())),
        },
        OperationKind::RecordPlayIntent {
            source: PlaySource::Artist(crate::ArtistId("artist:Band".into())),
        },
        OperationKind::RecordPlayIntent {
            source: PlaySource::Tag(TAG),
        },
        OperationKind::Observed {
            clock: [(DeviceId(5), 3), (DeviceId(9), 1)].into_iter().collect(),
        },
        OperationKind::RegisterTrack(NewTrack {
            blob: BlobId([7; 32]),
            size: 12_345_678,
            duration_seconds: 215,
            title: "Song".into(),
            artists: TrackArtists::new(vec![
                TrackArtist {
                    name: "Band".into(),
                    sort_name: Some("Bowie, David".into()),
                },
                TrackArtist::new("Guest"),
            ])
            .unwrap(),
            album: Some("Album".into()),
            album_artist: None,
            album_artist_sort_name: Some("Bowie, David".into()),
            track_number: Some(3),
            disc_number: None,
            year: Some(1999),
            lyrics: Some("First line\n\nÚltima línea".into()),
            timed_lyrics: Some(TimedLyrics {
                unit: LyricTimeUnit::Milliseconds,
                cues: vec![LyricCue {
                    timestamp: 100,
                    text: "First line".into(),
                }],
            }),
            cover: Some(Cover {
                blob: BlobId([8; 32]),
                size: 4096,
            }),
            loudness: Some(Loudness::from_hundredths(-1234)),
        }),
        OperationKind::RegisterTrack(NewTrack {
            blob: BlobId([7; 32]),
            size: 12_345_678,
            duration_seconds: 215,
            title: "Song".into(),
            artists: TrackArtists::default(),
            album: None,
            album_artist: None,
            album_artist_sort_name: None,
            track_number: None,
            disc_number: None,
            year: None,
            lyrics: None,
            timed_lyrics: None,
            cover: None,
            loudness: None,
        }),
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Title("Better title".into()),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Artists(TrackArtists::one("Better artist")),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Artists(TrackArtists::default()),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Artists(artist_list(8)),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Album(Some("Better album".into())),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Album(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::AlbumArtist(Some("Various".into())),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::AlbumArtist(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::TrackNumber(Some(3)),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::TrackNumber(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::DiscNumber(Some(2)),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::DiscNumber(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Year(Some(2001)),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Year(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Cover(Some(Cover {
                blob: BlobId([1; 32]),
                size: 4096,
            })),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Cover(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::AlbumArtistSortName(Some("Bowie, David".into())),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::AlbumArtistSortName(None),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(Some(Loudness::from_hundredths(-1234))),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(None),
        },
        OperationKind::DeleteTrack {
            tracks: vec![TRACK],
        },
        OperationKind::DeleteTrack { tracks: tracks(3) },
        OperationKind::RecordPlay {
            track: TRACK,
            seconds: 215,
        },
        OperationKind::RegisterTag {
            name: "jazz é".into(),
            image: Cover {
                blob: BlobId([4; 32]),
                size: 2048,
            },
        },
        OperationKind::DeleteTag { tag: TAG },
        OperationKind::MoveTrackInTag {
            track: TRACK,
            tag: TAG,
            position: Position::between(&Position::first(), &Position::first().after().unwrap())
                .unwrap(),
        },
        OperationKind::AddTagToTrack {
            tag: TAG,
            entries: vec![(TRACK, Position::first())],
        },
        OperationKind::AddTagToTrack {
            tag: TAG,
            entries: tracks(2)
                .into_iter()
                .zip(Position::spread(None, None, 2).unwrap())
                .collect(),
        },
        OperationKind::RemoveTagFromTrack {
            tag: TAG,
            tracks: vec![TRACK],
        },
        OperationKind::RemoveTagFromTrack {
            tag: TAG,
            tracks: tracks(3),
        },
        OperationKind::AddDevice {
            device: DeviceId(76),
            key: DeviceKey([3; 33]),
            name: "Phone".into(),
        },
        OperationKind::DescribeDevice {
            device: DeviceId(77),
            name: "Old phone".into(),
            platform: DevicePlatform::Android,
        },
        OperationKind::RemoveDevice {
            device: DeviceId(77),
        },
        OperationKind::InitializeDiscoverySecret {
            secret: DiscoverySecret([9; 32]),
        },
        OperationKind::AcquiredFiles {
            blobs: vec![BlobId([5; 32]), BlobId([7; 32])],
        },
        OperationKind::ReleasedFiles {
            blobs: vec![BlobId([6; 32])],
        },
    ]
}

/// `count` distinct blobs in increasing order.
fn blobs(count: usize) -> Vec<BlobId> {
    (0..count)
        .map(|index| {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&(index as u64).to_be_bytes());
            BlobId(bytes)
        })
        .collect()
}

#[test]
fn tag_fields_use_the_specified_bytes_and_general_text_limit() {
    for (kind, code, field) in [
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Name("a".into()),
            },
            kind::SET_TAG_FIELD,
            0,
        ),
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Description(Some("a".into())),
            },
            kind::SET_TAG_FIELD,
            1,
        ),
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Description(None),
            },
            kind::SET_TAG_FIELD,
            1,
        ),
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Image(Cover {
                    blob: BlobId([2; 32]),
                    size: 10,
                }),
            },
            kind::SET_TAG_FIELD,
            2,
        ),
    ] {
        let operation = op(kind);
        let mut bytes = encode(&operation).unwrap();
        assert_eq!(bytes[HEADER_SIZE - 1], code);
        assert_eq!(bytes[HEADER_SIZE + 12], field);
        assert_eq!(decode(&bytes).unwrap(), operation);
        bytes[HEADER_SIZE + 12] = 3;
        assert!(matches!(
            decode(&bytes),
            Err(DecodeError::UnknownTag {
                what: "tag field",
                tag: 3
            })
        ));
    }
    assert!(
        op(OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description(Some("x".repeat(241)))
        })
        .validate()
        .is_ok()
    );
    assert!(matches!(
        op(OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description(Some("x".repeat(super::super::MAX_TEXT_BYTES + 1)))
        })
        .validate(),
        Err(super::super::InvalidOperation::TextTooLong(_))
    ));
}

#[test]
fn tag_names_have_at_most_64_characters() {
    let register = |name: String| {
        op(OperationKind::RegisterTag {
            name,
            image: Cover {
                blob: BlobId([4; 32]),
                size: 1,
            },
        })
        .validate()
    };
    let rename = |name: String| {
        op(OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Name(name),
        })
        .validate()
    };
    assert!(register("é".repeat(64)).is_ok());
    assert!(rename("é".repeat(64)).is_ok());
    assert_eq!(
        register("é".repeat(65)),
        Err(super::super::InvalidOperation::TagNameTooLong(65))
    );
    assert_eq!(
        rename("x".repeat(65)),
        Err(super::super::InvalidOperation::TagNameTooLong(65))
    );
    assert_eq!(
        rename(String::new()),
        Err(super::super::InvalidOperation::EmptyRequiredText)
    );
}

#[test]
fn device_platforms_round_trip_and_unknown_codes_are_rejected() {
    let describe = |platform| {
        op(OperationKind::DescribeDevice {
            device: LAPTOP,
            name: "Laptop".into(),
            platform,
        })
    };
    for platform in [
        DevicePlatform::Linux,
        DevicePlatform::MacOs,
        DevicePlatform::Windows,
        DevicePlatform::Android,
        DevicePlatform::Ios,
    ] {
        let operation = describe(platform);
        let mut bytes = encode(&operation).unwrap();
        assert_eq!(*bytes.last().unwrap(), platform as u8);
        assert_eq!(decode(&bytes).unwrap(), operation);
        for tag in [0, 6] {
            *bytes.last_mut().unwrap() = tag;
            assert!(matches!(
                decode(&bytes),
                Err(DecodeError::UnknownTag {
                    what: "device platform",
                    tag: t
                }) if t == tag
            ));
        }
    }
}

#[test]
fn a_device_only_describes_itself_with_a_name() {
    let describe = |device, name: &str| {
        op(OperationKind::DescribeDevice {
            device,
            name: name.into(),
            platform: DevicePlatform::Linux,
        })
        .validate()
    };
    assert!(describe(LAPTOP, "Laptop").is_ok());
    assert_eq!(
        describe(DeviceId(5), "Laptop"),
        Err(super::super::InvalidOperation::DescribeOtherDevice)
    );
    assert_eq!(
        describe(LAPTOP, ""),
        Err(super::super::InvalidOperation::EmptyRequiredText)
    );
}

#[test]
fn file_kinds_have_their_bytes() {
    let kind_byte = |kind| encode(&op(kind)).unwrap()[HEADER_SIZE - 1];
    let blobs = vec![BlobId([5; 32])];
    assert_eq!(
        kind_byte(OperationKind::AcquiredFiles {
            blobs: blobs.clone()
        }),
        kind::ACQUIRED_FILES
    );
    assert_eq!(
        kind_byte(OperationKind::ReleasedFiles { blobs }),
        kind::RELEASED_FILES
    );
}

/// The stored body of a one-blob list is `01 00` then the blob id.
#[test]
fn a_one_blob_body_is_the_count_then_the_blob() {
    let kind = OperationKind::AcquiredFiles {
        blobs: vec![BlobId([5; 32])],
    };
    let body = encode_payload(&kind).unwrap();
    assert_eq!(body[..2], [1, 0]);
    assert_eq!(body[2..], [5; 32]);
    assert_eq!(body.len(), 34);
}

/// Over `Operation`, in memory and on the wire.
fn file_list_operation(blobs: Vec<BlobId>) -> Operation {
    op(OperationKind::ReleasedFiles { blobs })
}

/// A `ReleasedFiles` encoding with a hand-written list, bypassing validation.
fn file_list_bytes(count: u16, list: &[BlobId]) -> Vec<u8> {
    let mut bytes = encode(&file_list_operation(blobs(1))).unwrap();
    bytes.truncate(HEADER_SIZE);
    bytes.extend_from_slice(&count.to_le_bytes());
    for blob in list {
        bytes.extend_from_slice(&blob.0);
    }
    bytes
}

#[test]
fn file_lists_round_trip_from_one_blob_to_the_cap() {
    for count in [1, 2, MAX_FILES_PER_OPERATION] {
        let operation = file_list_operation(blobs(count));
        assert_eq!(operation.validate(), Ok(()));
        let bytes = encode(&operation).unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE + 2 + 32 * count);
        assert_eq!(decode(&bytes).unwrap(), operation);
    }
}

#[test]
fn only_canonical_file_lists_decode_and_validate() {
    let list = blobs(3);
    assert!(decode(&file_list_bytes(3, &list)).is_ok());
    // Count 0 and above the cap are refused before any blob is read.
    assert_eq!(
        decode(&file_list_bytes(0, &[])),
        Err(DecodeError::BadListCount {
            what: "files",
            len: 0,
            max: MAX_FILES_PER_OPERATION,
        })
    );
    assert_eq!(
        decode(&file_list_bytes(901, &[])),
        Err(DecodeError::BadListCount {
            what: "files",
            len: 901,
            max: MAX_FILES_PER_OPERATION,
        })
    );
    assert_eq!(
        decode(&file_list_bytes(u16::MAX, &[])),
        Err(DecodeError::BadListCount {
            what: "files",
            len: usize::from(u16::MAX),
            max: MAX_FILES_PER_OPERATION,
        })
    );
    // A promised blob that is missing.
    assert_eq!(
        decode(&file_list_bytes(3, &list[..2])),
        Err(DecodeError::Truncated)
    );
    let unsorted = vec![list[1], list[0]];
    assert_eq!(
        decode(&file_list_bytes(2, &unsorted)),
        Err(DecodeError::NonCanonicalList("files"))
    );
    let duplicate = vec![list[0], list[0]];
    assert_eq!(
        decode(&file_list_bytes(2, &duplicate)),
        Err(DecodeError::NonCanonicalList("files"))
    );

    use super::super::InvalidOperation;
    assert_eq!(
        file_list_operation(Vec::new()).validate(),
        Err(InvalidOperation::BadListCount {
            what: "files",
            len: 0,
            max: MAX_FILES_PER_OPERATION,
        })
    );
    assert_eq!(
        file_list_operation(blobs(MAX_FILES_PER_OPERATION + 1)).validate(),
        Err(InvalidOperation::BadListCount {
            what: "files",
            len: MAX_FILES_PER_OPERATION + 1,
            max: MAX_FILES_PER_OPERATION,
        })
    );
    assert_eq!(
        file_list_operation(unsorted).validate(),
        Err(InvalidOperation::ListNotCanonical("files"))
    );
    assert_eq!(
        file_list_operation(duplicate).validate(),
        Err(InvalidOperation::ListNotCanonical("files"))
    );
}

#[test]
fn track_and_tag_lists_validate_and_round_trip() {
    use super::super::InvalidOperation;

    // DeleteTrack and RemoveTagFromTrack round-trip up to MAX_TRACKS_PER_OPERATION.
    for count in [1, 2, MAX_TRACKS_PER_OPERATION] {
        for kind in [
            OperationKind::DeleteTrack {
                tracks: tracks(count),
            },
            OperationKind::RemoveTagFromTrack {
                tag: TAG,
                tracks: tracks(count),
            },
        ] {
            let operation = op(kind);
            assert_eq!(operation.validate(), Ok(()));
            let bytes = encode(&operation).unwrap();
            assert!(bytes.len() <= MAX_OP_BYTES);
            assert_eq!(decode(&bytes).unwrap(), operation);
        }
    }

    // AddTagToTrack round-trips up to MAX_TAG_ADDS_PER_OPERATION even with max positions.
    let max_pos = Position::from_bytes(vec![1; MAX_POSITION_BYTES]).unwrap();
    for count in [1, 2, MAX_TAG_ADDS_PER_OPERATION] {
        let entries = tracks(count)
            .into_iter()
            .map(|t| (t, max_pos.clone()))
            .collect();
        let operation = op(OperationKind::AddTagToTrack { tag: TAG, entries });
        assert_eq!(operation.validate(), Ok(()));
        let bytes = encode(&operation).unwrap();
        assert!(bytes.len() <= MAX_OP_BYTES);
        assert_eq!(decode(&bytes).unwrap(), operation);
    }

    // One more entry with max positions would exceed MAX_OP_BYTES: cap is tight.
    let over_entries: Vec<_> = tracks(MAX_TAG_ADDS_PER_OPERATION + 1)
        .into_iter()
        .map(|t| (t, max_pos.clone()))
        .collect();
    assert_eq!(
        op(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: over_entries.clone(),
        })
        .validate(),
        Err(InvalidOperation::BadListCount {
            what: "tag entries",
            len: MAX_TAG_ADDS_PER_OPERATION + 1,
            max: MAX_TAG_ADDS_PER_OPERATION,
        })
    );
    assert!(matches!(
        encode(&op(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: over_entries,
        })),
        Err(EncodeError::OperationTooLarge(_))
    ));

    // Empty, oversized, unsorted, and duplicate lists are rejected on validate and decode.
    let pair = tracks(2);
    let unsorted = vec![pair[1], pair[0]];
    let dup = vec![pair[0], pair[0]];

    for make in [
        (|t| OperationKind::DeleteTrack { tracks: t }) as fn(Vec<TrackId>) -> OperationKind,
        (|t| OperationKind::RemoveTagFromTrack {
            tag: TAG,
            tracks: t,
        }),
    ] {
        assert_eq!(
            op(make(Vec::new())).validate(),
            Err(InvalidOperation::BadListCount {
                what: "tracks",
                len: 0,
                max: MAX_TRACKS_PER_OPERATION,
            })
        );
        assert_eq!(
            op(make(tracks(MAX_TRACKS_PER_OPERATION + 1))).validate(),
            Err(InvalidOperation::BadListCount {
                what: "tracks",
                len: MAX_TRACKS_PER_OPERATION + 1,
                max: MAX_TRACKS_PER_OPERATION,
            })
        );
        assert_eq!(
            op(make(unsorted.clone())).validate(),
            Err(InvalidOperation::ListNotCanonical("tracks"))
        );
        assert_eq!(
            op(make(dup.clone())).validate(),
            Err(InvalidOperation::ListNotCanonical("tracks"))
        );
        let empty_wire = encode(&op(make(Vec::new()))).unwrap();
        assert_eq!(
            decode(&empty_wire),
            Err(DecodeError::BadListCount {
                what: "tracks",
                len: 0,
                max: MAX_TRACKS_PER_OPERATION,
            })
        );
        let over_wire = encode(&op(make(tracks(MAX_TRACKS_PER_OPERATION + 1)))).unwrap();
        assert_eq!(
            decode(&over_wire),
            Err(DecodeError::BadListCount {
                what: "tracks",
                len: MAX_TRACKS_PER_OPERATION + 1,
                max: MAX_TRACKS_PER_OPERATION,
            })
        );
        let unsorted_wire = encode(&op(make(unsorted.clone()))).unwrap();
        assert_eq!(
            decode(&unsorted_wire),
            Err(DecodeError::NonCanonicalList("tracks"))
        );
        let dup_wire = encode(&op(make(dup.clone()))).unwrap();
        assert_eq!(
            decode(&dup_wire),
            Err(DecodeError::NonCanonicalList("tracks"))
        );
    }

    assert_eq!(
        op(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: Vec::new(),
        })
        .validate(),
        Err(InvalidOperation::BadListCount {
            what: "tag entries",
            len: 0,
            max: MAX_TAG_ADDS_PER_OPERATION,
        })
    );
    let unsorted_entries = vec![(pair[1], Position::first()), (pair[0], Position::first())];
    let dup_entries = vec![(pair[0], Position::first()), (pair[0], Position::first())];
    assert_eq!(
        op(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: unsorted_entries.clone(),
        })
        .validate(),
        Err(InvalidOperation::ListNotCanonical("tag entries"))
    );
    assert_eq!(
        op(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: dup_entries.clone(),
        })
        .validate(),
        Err(InvalidOperation::ListNotCanonical("tag entries"))
    );
    assert_eq!(
        decode(
            &encode(&op(OperationKind::AddTagToTrack {
                tag: TAG,
                entries: Vec::new(),
            }))
            .unwrap()
        ),
        Err(DecodeError::BadListCount {
            what: "tag entries",
            len: 0,
            max: MAX_TAG_ADDS_PER_OPERATION,
        })
    );
    assert_eq!(
        decode(
            &encode(&op(OperationKind::AddTagToTrack {
                tag: TAG,
                entries: unsorted_entries,
            }))
            .unwrap()
        ),
        Err(DecodeError::NonCanonicalList("tag entries"))
    );
    assert_eq!(
        decode(
            &encode(&op(OperationKind::AddTagToTrack {
                tag: TAG,
                entries: dup_entries,
            }))
            .unwrap()
        ),
        Err(DecodeError::NonCanonicalList("tag entries"))
    );
}

#[test]
fn a_file_list_too_long_for_its_count_is_not_truncated() {
    let blobs = (0..=u32::from(u16::MAX))
        .map(|index| {
            let mut bytes = [0; 32];
            bytes[..4].copy_from_slice(&index.to_be_bytes());
            BlobId(bytes)
        })
        .collect::<Vec<_>>();
    assert!(matches!(
        encode_payload(&OperationKind::AcquiredFiles { blobs }),
        Err(EncodeError::ListTooLong { what: "files", .. })
    ));
}

/// A valid operation of kind `code` with every field at its cap, so its
/// encoding is as large as the kind allows. Exhaustive over the kind codes.
fn worst_case(code: u8) -> OperationKind {
    let text = |bytes| "a".repeat(bytes);
    let cover = Cover {
        blob: BlobId([2; 32]),
        size: u64::MAX,
    };
    // Four bytes per character, the worst case of a tag name.
    let tag_name = "😀".repeat(crate::ops::MAX_TAG_NAME_CHARS);
    let max_position = Position::from_bytes(vec![1; MAX_POSITION_BYTES]).unwrap();
    match code {
        0 => OperationKind::Observed {
            clock: (1..=MAX_DEVICES as u64)
                .map(|device| (DeviceId(device), u32::MAX))
                .collect(),
        },
        1 => OperationKind::RegisterTrack(NewTrack {
            blob: BlobId([1; 32]),
            size: u64::MAX,
            duration_seconds: u32::MAX,
            title: text(MAX_TEXT_BYTES),
            artists: max_artists(),
            album: Some(text(MAX_TEXT_BYTES)),
            album_artist: Some(text(MAX_TEXT_BYTES)),
            album_artist_sort_name: Some(text(MAX_TEXT_BYTES)),
            track_number: Some(u32::MAX),
            disc_number: Some(u32::MAX),
            year: Some(u32::MAX),
            lyrics: Some(text(MAX_LYRICS_BYTES)),
            // One cue: 1 byte of unit, 4 of timestamp, 2 of length.
            timed_lyrics: Some(TimedLyrics {
                unit: LyricTimeUnit::MpegFrames,
                cues: vec![LyricCue {
                    timestamp: u32::MAX,
                    text: text(MAX_LYRICS_BYTES - 7),
                }],
            }),
            cover: Some(cover),
            loudness: Some(Loudness::from_hundredths(Loudness::MAX_HUNDREDTHS)),
        }),
        2 => OperationKind::SetTrackField {
            track: TRACK,
            // The artist list is the largest value of a track field.
            value: TrackValue::Artists(max_artists()),
        },
        3 => OperationKind::DeleteTrack {
            tracks: tracks(MAX_TRACKS_PER_OPERATION),
        },
        4 => OperationKind::RecordPlay {
            track: TRACK,
            seconds: u32::MAX,
        },
        5 => OperationKind::RecordPlayIntent {
            source: PlaySource::Album(crate::AlbumId(text(MAX_BROWSING_ID_BYTES))),
        },
        6 => OperationKind::SetArtistField {
            artist: crate::ArtistId(text(MAX_BROWSING_ID_BYTES)),
            value: ArtistValue::Image(Some(cover)),
        },
        7 => OperationKind::RegisterTag {
            name: tag_name,
            image: cover,
        },
        8 => OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description(Some(text(MAX_TEXT_BYTES))),
        },
        9 => OperationKind::DeleteTag { tag: TAG },
        10 => OperationKind::AddTagToTrack {
            tag: TAG,
            entries: tracks(MAX_TAG_ADDS_PER_OPERATION)
                .into_iter()
                .map(|track| (track, max_position.clone()))
                .collect(),
        },
        11 => OperationKind::MoveTrackInTag {
            track: TRACK,
            tag: TAG,
            position: max_position,
        },
        12 => OperationKind::RemoveTagFromTrack {
            tag: TAG,
            tracks: tracks(MAX_TRACKS_PER_OPERATION),
        },
        13 => OperationKind::AddDevice {
            device: DeviceId(u64::MAX),
            key: DeviceKey([3; 33]),
            name: text(MAX_TEXT_BYTES),
        },
        14 => OperationKind::DescribeDevice {
            device: LAPTOP,
            name: text(MAX_TEXT_BYTES),
            platform: DevicePlatform::Ios,
        },
        15 => OperationKind::RemoveDevice {
            device: DeviceId(u64::MAX),
        },
        16 => OperationKind::InitializeDiscoverySecret {
            secret: DiscoverySecret([9; 32]),
        },
        17 => OperationKind::AcquiredFiles {
            blobs: blobs(MAX_FILES_PER_OPERATION),
        },
        19 => OperationKind::RecordDuel {
            left: tracks(2)[0],
            right: tracks(2)[1],
            outcome: DuelOutcome::Draw,
        },
        18 => OperationKind::ReleasedFiles {
            blobs: blobs(MAX_FILES_PER_OPERATION),
        },
        _ => panic!("no worst case for kind code {code}"),
    }
}

/// Without a wildcard, so a new kind does not compile until it is listed
/// here, with the code `worst_case` must cover for it.
fn code_of(kind: &OperationKind) -> u8 {
    match kind {
        OperationKind::Observed { .. } => 0,
        OperationKind::RegisterTrack(_) => 1,
        OperationKind::SetTrackField { .. } => 2,
        OperationKind::DeleteTrack { .. } => 3,
        OperationKind::RecordPlay { .. } => 4,
        OperationKind::RecordPlayIntent { .. } => 5,
        OperationKind::SetArtistField { .. } => 6,
        OperationKind::RegisterTag { .. } => 7,
        OperationKind::SetTagField { .. } => 8,
        OperationKind::DeleteTag { .. } => 9,
        OperationKind::AddTagToTrack { .. } => 10,
        OperationKind::MoveTrackInTag { .. } => 11,
        OperationKind::RemoveTagFromTrack { .. } => 12,
        OperationKind::AddDevice { .. } => 13,
        OperationKind::DescribeDevice { .. } => 14,
        OperationKind::RemoveDevice { .. } => 15,
        OperationKind::InitializeDiscoverySecret { .. } => 16,
        OperationKind::AcquiredFiles { .. } => 17,
        OperationKind::ReleasedFiles { .. } => 18,
        OperationKind::RecordDuel { .. } => 19,
    }
}

/// `max_payload_bytes` is what the encoder writes for the largest valid
/// operation of every kind, which the compile-time check in `wire` relies on.
/// Every bound is exact (none is merely conservative).
#[test]
fn every_kind_reaches_its_max_payload_bytes() {
    for code in 0..=kind::LAST {
        let operation = op(worst_case(code));
        assert_eq!(code_of(&operation.kind), code);
        assert_eq!(kind_code(&operation.kind), code);
        assert_eq!(operation.validate(), Ok(()), "kind {code}");
        let bytes = encode(&operation).unwrap();
        assert_eq!(
            bytes.len(),
            HEADER_SIZE + max_payload_bytes(code),
            "kind {code}"
        );
        assert!(bytes.len() <= MAX_OP_BYTES);
        assert_eq!(decode(&bytes).unwrap(), operation, "kind {code}");
    }
    // The first code past `LAST` is unassigned: adding a kind makes this fail
    // until `LAST` and the checks above cover it.
    assert!(matches!(
        decode_payload(kind::LAST + 1, &[]),
        Err(DecodeError::UnknownTag { .. })
    ));
}

#[test]
fn loudness_is_track_field_9_with_an_optional_i16() {
    let set = encode(&op(OperationKind::SetTrackField {
        track: TRACK,
        value: TrackValue::Loudness(Some(Loudness::from_hundredths(-1234))),
    }))
    .unwrap();
    // The field byte, presence byte 1, then -1234 little-endian.
    assert_eq!(set[HEADER_SIZE + 12..], [9, 1, 0x2e, 0xfb]);
    let clear = encode(&op(OperationKind::SetTrackField {
        track: TRACK,
        value: TrackValue::Loudness(None),
    }))
    .unwrap();
    // The field byte, presence byte 0.
    assert_eq!(clear[HEADER_SIZE + 12..], [9, 0]);
}

#[test]
fn an_implausible_loudness_is_invalid() {
    let set = |hundredths| {
        op(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(Some(Loudness::from_hundredths(hundredths))),
        })
    };
    assert_eq!(set(-7000).validate(), Ok(()));
    assert_eq!(set(1000).validate(), Ok(()));
    assert_eq!(
        op(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(None),
        })
        .validate(),
        Ok(())
    );
    for hundredths in [-7001, 1001, i16::MIN, i16::MAX] {
        assert_eq!(
            set(hundredths).validate(),
            Err(crate::ops::InvalidOperation::ImplausibleLoudness(
                hundredths
            ))
        );
    }
    let Some(OperationKind::RegisterTrack(mut track)) = every_kind()
        .into_iter()
        .find(|kind| matches!(kind, OperationKind::RegisterTrack(_)))
    else {
        panic!("no track registration");
    };
    track.loudness = Some(Loudness::from_hundredths(1001));
    assert_eq!(
        op(OperationKind::RegisterTrack(track)).validate(),
        Err(crate::ops::InvalidOperation::ImplausibleLoudness(1001))
    );
}

#[test]
fn a_registered_track_ends_with_its_optional_loudness() {
    let Some(OperationKind::RegisterTrack(mut track)) = every_kind()
        .into_iter()
        .find(|kind| matches!(kind, OperationKind::RegisterTrack(_)))
    else {
        panic!("no track registration");
    };
    track.loudness = Some(Loudness::from_hundredths(-1234));
    let with = encode_payload(&OperationKind::RegisterTrack(track.clone())).unwrap();
    // The option tag, then -1234 little-endian.
    assert_eq!(with[with.len() - 3..], [1, 0x2e, 0xfb]);
    track.loudness = None;
    let without = encode_payload(&OperationKind::RegisterTrack(track)).unwrap();
    assert_eq!(without[without.len() - 1], 0);
    assert_eq!(with.len(), without.len() + 2);
}

#[test]
fn every_kind_round_trips() {
    for kind in every_kind() {
        let operation = op(kind);
        let bytes = encode(&operation).unwrap();
        assert_eq!(decode(&bytes).unwrap(), operation);
        let payload = encode_payload(&operation.kind).unwrap();
        assert_eq!(payload, &bytes[HEADER_SIZE..]);
        assert_eq!(
            decode_payload(kind_code(&operation.kind), &payload).unwrap(),
            operation.kind
        );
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
        size(OperationKind::RecordPlay {
            track: TRACK,
            seconds: 215,
        }),
        37
    );
    assert_eq!(
        size(OperationKind::DeleteTrack {
            tracks: vec![TRACK]
        }),
        HEADER_SIZE + 2 + 12
    );
    assert_eq!(
        size(OperationKind::AddTagToTrack {
            tag: TAG,
            entries: vec![(TRACK, Position::first())],
        }),
        HEADER_SIZE + 12 + 2 + 12 + 2 + 8
    );
    assert_eq!(
        size(OperationKind::RemoveTagFromTrack {
            tag: TAG,
            tracks: vec![TRACK],
        }),
        HEADER_SIZE + 12 + 2 + 12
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
        size(OperationKind::AcquiredFiles {
            blobs: vec![BlobId([1; 32])]
        }),
        HEADER_SIZE + 2 + 32
    );
    assert_eq!(
        size(OperationKind::ReleasedFiles {
            blobs: vec![BlobId([1; 32])]
        }),
        HEADER_SIZE + 2 + 32
    );
    assert_eq!(
        size(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Year(Some(1999))
        }),
        HEADER_SIZE + 12 + 1 + 1 + 4
    );
    assert_eq!(
        size(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Year(None)
        }),
        HEADER_SIZE + 12 + 1 + 1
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
        encode(&op(OperationKind::RegisterTag {
            name,
            image: Cover {
                blob: BlobId([4; 32]),
                size: 1,
            }
        })),
        Err(EncodeError::TextTooLong(_))
    ));
}
#[test]
fn invalid_positions_do_not_decode() {
    for bytes in [vec![0; 7], vec![0; 9]] {
        let mut encoded = encode(&op(OperationKind::MoveTrackInTag {
            track: TRACK,
            tag: TAG,
            position: Position::first(),
        }))
        .unwrap();
        encoded.truncate(HEADER_SIZE + 24);
        encoded.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        encoded.extend(bytes);
        assert_eq!(decode(&encoded), Err(DecodeError::InvalidPosition));
    }
}

#[test]
fn record_play_validation_and_max_op_size_invariants() {
    use super::super::{InvalidOperation, MAX_BROWSING_ID_BYTES, MAX_TEXT_BYTES};

    for seconds in [0, 30, 180] {
        assert!(
            op(OperationKind::RecordPlay {
                track: TRACK,
                seconds,
            })
            .validate()
            .is_ok()
        );
    }

    // Worst-case valid operation of each variable-length kind stays <= MAX_OP_BYTES.
    let max_text = "a".repeat(MAX_TEXT_BYTES);
    let max_track = op(OperationKind::RegisterTrack(NewTrack {
        blob: BlobId([1; 32]),
        size: u64::MAX,
        duration_seconds: u32::MAX,
        title: max_text.clone(),
        artists: max_artists(),
        album: Some(max_text.clone()),
        album_artist: Some(max_text.clone()),
        album_artist_sort_name: Some(max_text.clone()),
        track_number: Some(u32::MAX),
        disc_number: Some(u32::MAX),
        year: Some(u32::MAX),
        lyrics: Some("l".repeat(MAX_LYRICS_BYTES)),
        timed_lyrics: Some(TimedLyrics {
            unit: LyricTimeUnit::MpegFrames,
            cues: vec![LyricCue {
                timestamp: u32::MAX,
                text: "t".repeat(MAX_LYRICS_BYTES - 7),
            }],
        }),
        cover: Some(Cover {
            blob: BlobId([2; 32]),
            size: u64::MAX,
        }),
        loudness: Some(Loudness::from_hundredths(Loudness::MIN_HUNDREDTHS)),
    }));
    assert!(max_track.validate().is_ok());
    let encoded = encode(&max_track).unwrap();
    assert!(encoded.len() <= MAX_OP_BYTES);
    assert_eq!(decode(&encoded).unwrap(), max_track);
    assert!(decode(&encoded[..encoded.len() - 1]).is_err());

    let mut max_clock = Clock::new();
    for i in 1..=(MAX_DEVICES as u64) {
        max_clock.observe(OpId::new(DeviceId(i), 1));
    }
    let max_observed = op(OperationKind::Observed { clock: max_clock });
    assert!(max_observed.validate().is_ok());
    assert!(encode(&max_observed).unwrap().len() <= MAX_OP_BYTES);

    let mut over_clock = Clock::new();
    for i in 1..=((MAX_DEVICES + 1) as u64) {
        over_clock.observe(OpId::new(DeviceId(i), 1));
    }
    assert!(matches!(
        encode(&op(OperationKind::Observed { clock: over_clock })),
        Err(EncodeError::TooManyDevices(_))
    ));

    let max_intent = op(OperationKind::RecordPlayIntent {
        source: PlaySource::Album(crate::AlbumId("x".repeat(MAX_BROWSING_ID_BYTES))),
    });
    assert!(max_intent.validate().is_ok());
    assert!(encode(&max_intent).unwrap().len() <= MAX_OP_BYTES);
    assert_eq!(
        op(OperationKind::RecordPlayIntent {
            source: PlaySource::Album(crate::AlbumId("x".repeat(MAX_BROWSING_ID_BYTES + 1))),
        })
        .validate(),
        Err(InvalidOperation::BrowsingIdTooLong(
            MAX_BROWSING_ID_BYTES + 1
        ))
    );

    let max_pos = op(OperationKind::AddTagToTrack {
        tag: TAG,
        entries: vec![(
            TRACK,
            Position::from_bytes(vec![1; MAX_POSITION_BYTES]).unwrap(),
        )],
    });
    assert!(max_pos.validate().is_ok());
    assert!(encode(&max_pos).unwrap().len() <= MAX_OP_BYTES);
}

#[test]
fn blank_optional_text_is_rejected_in_registration_and_edits() {
    use crate::ops::InvalidOperation;

    for blank in ["", " \t\n"] {
        for value in [
            TrackValue::Album(Some(blank.into())),
            TrackValue::AlbumArtist(Some(blank.into())),
            TrackValue::AlbumArtistSortName(Some(blank.into())),
        ] {
            assert_eq!(
                op(OperationKind::SetTrackField {
                    track: TRACK,
                    value,
                })
                .validate(),
                Err(InvalidOperation::EmptyRequiredText)
            );
        }
        assert_eq!(
            op(OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Description(Some(blank.into())),
            })
            .validate(),
            Err(InvalidOperation::EmptyRequiredText)
        );
        for slot in 0..3 {
            let mut kind = every_kind()
                .into_iter()
                .find(|kind| matches!(kind, OperationKind::RegisterTrack(_)))
                .unwrap();
            if let OperationKind::RegisterTrack(track) = &mut kind {
                match slot {
                    0 => track.album = Some(blank.into()),
                    1 => track.album_artist = Some(blank.into()),
                    _ => track.album_artist_sort_name = Some(blank.into()),
                }
            }
            assert_eq!(
                op(kind).validate(),
                Err(InvalidOperation::EmptyRequiredText)
            );
        }
    }
}

#[test]
fn track_operations_reject_invalid_lyrics() {
    use crate::ops::InvalidOperation;

    let OperationKind::RegisterTrack(mut track) = every_kind()
        .into_iter()
        .find(|kind| matches!(kind, OperationKind::RegisterTrack(_)))
        .unwrap()
    else {
        unreachable!()
    };
    track.timed_lyrics = None;
    for text in [
        String::new(),
        "é".repeat(MAX_LYRICS_BYTES / 2 + 1),
        "line\0tail".into(),
    ] {
        track.lyrics = Some(text);
        assert!(matches!(
            op(OperationKind::RegisterTrack(track.clone())).validate(),
            Err(InvalidOperation::InvalidLyrics)
        ));
    }
    track.lyrics = None;

    let cue = |text| LyricCue {
        timestamp: 100,
        text,
    };
    for cues in [vec![], vec![cue("line\0tail".into())]] {
        track.timed_lyrics = Some(TimedLyrics {
            unit: LyricTimeUnit::Milliseconds,
            cues,
        });
        assert!(matches!(
            op(OperationKind::RegisterTrack(track.clone())).validate(),
            Err(InvalidOperation::InvalidTimedLyrics)
        ));
    }

    let mut timed = TimedLyrics {
        unit: LyricTimeUnit::Milliseconds,
        cues: vec![cue("x".repeat(MAX_LYRICS_BYTES - 14)), cue("y".into())],
    };
    assert_eq!(encode_timed_lyrics(&timed).unwrap().len(), MAX_LYRICS_BYTES);
    track.timed_lyrics = Some(timed.clone());
    assert!(
        op(OperationKind::RegisterTrack(track.clone()))
            .validate()
            .is_ok()
    );
    timed.cues[1].text.push('z');
    track.timed_lyrics = Some(timed);
    assert!(matches!(
        op(OperationKind::RegisterTrack(track)).validate(),
        Err(InvalidOperation::InvalidTimedLyrics)
    ));
}

#[test]
fn decoding_rejects_malformed_timed_lyrics() {
    for (bytes, error) in [
        (b"".as_slice(), DecodeError::Truncated),
        (b"\x03".as_slice(), DecodeError::InvalidTimedLyrics),
        (b"\x01".as_slice(), DecodeError::InvalidTimedLyrics),
        (b"\x01\0\0\0\0\x02\0a".as_slice(), DecodeError::Truncated),
        (
            b"\x01\0\0\0\0\x01\0\0".as_slice(),
            DecodeError::InvalidTimedLyrics,
        ),
        (
            b"\x01\0\0\0\0\x01\0\xff".as_slice(),
            DecodeError::InvalidText,
        ),
        (
            &vec![0; MAX_LYRICS_BYTES + 1],
            DecodeError::InvalidTimedLyrics,
        ),
    ] {
        assert_eq!(decode_timed_lyrics(bytes), Err(error));
    }
}

#[test]
fn artist_lists_round_trip_and_bad_lists_are_rejected() {
    for count in [0, 1, 8] {
        let operation = op(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Artists(artist_list(count)),
        });
        assert!(operation.validate().is_ok());
        assert_eq!(decode(&encode(&operation).unwrap()).unwrap(), operation);
    }

    // The list sits after the header (21), track id (12) and field tag (1).
    let payload = |entries: &[(&str, Option<&str>)]| {
        let mut encoder = Encoder::default();
        encoder.op_id(OpId::new(LAPTOP, 42));
        encoder.u64(1_730_000_000_000);
        encoder.u8(kind::SET_TRACK_FIELD);
        encoder.op_id(TRACK.0);
        encoder.u8(field_tag(TrackField::Artists));
        encoder.u8(entries.len() as u8);
        for (name, sort) in entries {
            encoder.text(name).unwrap();
            encoder.option_text(*sort).unwrap();
        }
        encoder.finish()
    };
    assert!(decode(&payload(&[("A", Some("a")), ("B", None)])).is_ok());
    let nine: Vec<(&str, Option<&str>)> = ["1", "2", "3", "4", "5", "6", "7", "8", "9"]
        .into_iter()
        .map(|name| (name, None))
        .collect();
    assert_eq!(
        decode(&payload(&nine)),
        Err(DecodeError::InvalidArtists(InvalidTrackArtists::TooMany(9)))
    );
    assert!(matches!(
        decode(&payload(&[("A", None), ("A", None)])),
        Err(DecodeError::InvalidArtists(
            InvalidTrackArtists::DuplicateName(_)
        ))
    ));
    assert_eq!(
        decode(&payload(&[(" ", None)])),
        Err(DecodeError::InvalidArtists(InvalidTrackArtists::BlankName))
    );
    assert_eq!(
        decode(&payload(&[("A", Some(""))])),
        Err(DecodeError::InvalidArtists(
            InvalidTrackArtists::BlankSortName
        ))
    );

    // One text over its limit is the operation's, not the list's, error.
    let long = TrackArtists::one("a".repeat(MAX_TEXT_BYTES + 1));
    assert_eq!(
        op(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Artists(long),
        })
        .validate(),
        Err(crate::ops::InvalidOperation::TextTooLong(
            MAX_TEXT_BYTES + 1
        ))
    );
}

#[test]
fn duel_outcomes_are_explicit_and_require_distinct_tracks() {
    let ids = tracks(2);
    for (tag, outcome) in [DuelOutcome::Left, DuelOutcome::Right, DuelOutcome::Draw]
        .into_iter()
        .enumerate()
    {
        let decision = op(OperationKind::RecordDuel {
            left: ids[0],
            right: ids[1],
            outcome,
        });
        let mut bytes = encode(&decision).unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE + 25);
        assert_eq!(bytes.last(), Some(&(tag as u8)));
        assert_eq!(decode(&bytes).unwrap(), decision);
        *bytes.last_mut().unwrap() = 3;
        assert!(matches!(
            decode(&bytes),
            Err(DecodeError::UnknownTag {
                what: "duel outcome",
                tag: 3
            })
        ));
    }
    let invalid = op(OperationKind::RecordDuel {
        left: TRACK,
        right: TRACK,
        outcome: DuelOutcome::Draw,
    });
    assert_eq!(
        invalid.validate(),
        Err(crate::ops::InvalidOperation::SelfDuel)
    );
}

#[test]
fn track_field_tag_ten_is_unassigned() {
    let mut payload = encode_payload(&OperationKind::SetTrackField {
        track: TRACK,
        value: TrackValue::Loudness(None),
    })
    .unwrap();
    payload[12] = 10;
    assert!(matches!(
        decode_payload(kind::SET_TRACK_FIELD, &payload),
        Err(DecodeError::UnknownTag {
            what: "track field",
            tag: 10
        })
    ));
}
