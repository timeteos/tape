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
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description("Late night é".into()),
        },
        OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Image {
                blob: BlobId([9; 32]),
                size: 8192,
            },
        },
        OperationKind::ClearTagField {
            tag: TAG,
            field: TagField::Description,
        },
        OperationKind::ClearTagField {
            tag: TAG,
            field: TagField::Image,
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
            artist: "Band".into(),
            album: Some("Album".into()),
            album_artist: None,
            artist_sort_name: Some("Bowie, David".into()),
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
        }),
        OperationKind::RegisterTrack(NewTrack {
            blob: BlobId([7; 32]),
            size: 12_345_678,
            duration_seconds: 215,
            title: "Song".into(),
            artist: "Band".into(),
            album: None,
            album_artist: None,
            artist_sort_name: None,
            album_artist_sort_name: None,
            track_number: None,
            disc_number: None,
            year: None,
            lyrics: None,
            timed_lyrics: None,
            cover: None,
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
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::ArtistSortName("Bowie, David".into()),
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::AlbumArtistSortName("Bowie, David".into()),
        },
        OperationKind::ClearTrackField {
            track: TRACK,
            field: TrackField::ArtistSortName,
        },
        OperationKind::ClearTrackField {
            track: TRACK,
            field: TrackField::AlbumArtistSortName,
        },
        OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(Loudness::from_hundredths(-1234)),
        },
        OperationKind::ClearTrackField {
            track: TRACK,
            field: TrackField::Loudness,
        },
        OperationKind::DeleteTrack { track: TRACK },
        OperationKind::RecordPlay {
            track: TRACK,
            listens: 1,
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
        OperationKind::MoveTrackInTag {
            track: TRACK,
            tag: TAG,
            position: Position::between(&Position::first(), &Position::first().after().unwrap())
                .unwrap(),
        },
        OperationKind::AddTagToTrack {
            track: TRACK,
            tag: TAG,
            position: Position::first(),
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
        OperationKind::AcquiredFile {
            blob: BlobId([5; 32]),
        },
        OperationKind::ReleasedFile {
            blob: BlobId([6; 32]),
        },
    ]
}

#[test]
fn tag_fields_use_the_specified_bytes_and_general_text_limit() {
    for (kind, code, field) in [
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Description("a".into()),
            },
            18,
            0,
        ),
        (
            OperationKind::SetTagField {
                tag: TAG,
                value: TagValue::Image {
                    blob: BlobId([2; 32]),
                    size: 10,
                },
            },
            18,
            1,
        ),
        (
            OperationKind::ClearTagField {
                tag: TAG,
                field: TagField::Description,
            },
            19,
            0,
        ),
        (
            OperationKind::ClearTagField {
                tag: TAG,
                field: TagField::Image,
            },
            19,
            1,
        ),
    ] {
        let operation = op(kind);
        let mut bytes = encode(&operation).unwrap();
        assert_eq!(bytes[HEADER_SIZE - 1], code);
        assert_eq!(bytes[HEADER_SIZE + 12], field);
        assert_eq!(decode(&bytes).unwrap(), operation);
        bytes[HEADER_SIZE + 12] = 2;
        assert!(matches!(
            decode(&bytes),
            Err(DecodeError::UnknownTag {
                what: "tag field",
                tag: 2
            })
        ));
    }
    assert!(
        op(OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description("x".repeat(241))
        })
        .validate()
        .is_ok()
    );
    assert!(matches!(
        op(OperationKind::SetTagField {
            tag: TAG,
            value: TagValue::Description("x".repeat(super::super::MAX_TEXT_BYTES + 1))
        })
        .validate(),
        Err(super::super::InvalidOperation::TextTooLong(_))
    ));
}

#[test]
fn tag_names_have_at_most_64_characters() {
    let register = |name: String| op(OperationKind::RegisterTag { name }).validate();
    let rename = |name: String| op(OperationKind::RenameTag { tag: TAG, name }).validate();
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
    let blob = BlobId([5; 32]);
    assert_eq!(kind_byte(OperationKind::AcquiredFile { blob }), 15);
    assert_eq!(kind_byte(OperationKind::ReleasedFile { blob }), 16);
}

#[test]
fn loudness_is_track_field_10_with_an_i16() {
    let set = encode(&op(OperationKind::SetTrackField {
        track: TRACK,
        value: TrackValue::Loudness(Loudness::from_hundredths(-1234)),
    }))
    .unwrap();
    // The field byte, then -1234 little-endian.
    assert_eq!(set[HEADER_SIZE + 12..], [10, 0x2e, 0xfb]);
    let clear = encode(&op(OperationKind::ClearTrackField {
        track: TRACK,
        field: TrackField::Loudness,
    }))
    .unwrap();
    assert_eq!(clear[HEADER_SIZE + 12..], [10]);
}

#[test]
fn an_implausible_loudness_is_invalid() {
    let set = |hundredths| {
        op(OperationKind::SetTrackField {
            track: TRACK,
            value: TrackValue::Loudness(Loudness::from_hundredths(hundredths)),
        })
    };
    assert_eq!(set(-7000).validate(), Ok(()));
    assert_eq!(set(1000).validate(), Ok(()));
    for hundredths in [-7001, 1001, i16::MIN, i16::MAX] {
        assert_eq!(
            set(hundredths).validate(),
            Err(crate::ops::InvalidOperation::ImplausibleLoudness(
                hundredths
            ))
        );
    }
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
            listens: 1,
            seconds: 215,
        }),
        41
    );
    assert_eq!(
        size(OperationKind::AddTagToTrack {
            track: TRACK,
            tag: TAG,
            position: Position::first()
        }),
        55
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

    assert_eq!(
        op(OperationKind::RecordPlay {
            track: TRACK,
            listens: 0,
            seconds: 0,
        })
        .validate(),
        Err(InvalidOperation::EmptyPlay)
    );
    for (listens, seconds) in [(1, 0), (0, 30), (1, 180)] {
        assert!(
            op(OperationKind::RecordPlay {
                track: TRACK,
                listens,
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
        artist: max_text.clone(),
        album: Some(max_text.clone()),
        album_artist: Some(max_text.clone()),
        artist_sort_name: Some(max_text.clone()),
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
        track: TRACK,
        tag: TAG,
        position: Position::from_bytes(vec![1; MAX_POSITION_BYTES]).unwrap(),
    });
    assert!(max_pos.validate().is_ok());
    assert!(encode(&max_pos).unwrap().len() <= MAX_OP_BYTES);
}

#[test]
fn blank_sort_names_are_rejected_in_registration_and_edits() {
    for blank in ["", " \t\n"] {
        for value in [
            TrackValue::ArtistSortName(blank.into()),
            TrackValue::AlbumArtistSortName(blank.into()),
        ] {
            assert!(
                op(OperationKind::SetTrackField {
                    track: TRACK,
                    value
                })
                .validate()
                .is_err()
            );
        }
        for album in [false, true] {
            let mut kind = every_kind()
                .into_iter()
                .find(|kind| matches!(kind, OperationKind::RegisterTrack(_)))
                .unwrap();
            if let OperationKind::RegisterTrack(track) = &mut kind {
                if album {
                    track.album_artist_sort_name = Some(blank.into());
                } else {
                    track.artist_sort_name = Some(blank.into());
                }
            }
            assert!(op(kind).validate().is_err());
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
