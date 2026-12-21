use super::*;

#[test]
fn the_app_opening_is_a_state_of_its_own() {
    let json = serde_json::to_value(AppStateDto::try_from(StateView::Loading).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({ "state": "loading" }));
}

#[test]
fn tracklist_pages_serialize_rows_with_metadata_and_absolute_positions() {
    let row = tape_app::TrackRowViewModel {
        id: "track".into(),
        title: "Song".into(),
        artist: "Artist".into(),
        artist_line: String::new(),
        artist_id: None,
        artists: Vec::new(),
        album: None,
        album_id: None,
        track_number: None,
        disc_number: None,
        year: None,
        artwork: Some(tape_app::Artwork {
            thumbnails: vec![(64, "/cache/cover.jpg".into())],
            original: Some("/files/cover.jpg".into()),
            size: tape_app::ImageSize {
                width: 600,
                height: 600,
            },
        }),
        duration_ms: Some(90_000),
        listen_count: 0,
        rating: None,
        size_bytes: None,
        blob: None,
        file: tape_app::FileStatus::Missing,
        reported_on: Vec::new(),
    };
    let dto = TracklistDto::try_from(tape_app::TracklistViewModel {
        version: Default::default(),
        replacement: Some(u64::MAX),
        total_count: 25,
        visible_range: 9..12,
        rows: vec![row; 3],
        entries: vec![4, 7, 2],
        head: Some(10),
        queue_len: 5,
        repeat: tape_app::Repeat::All,
    })
    .unwrap();
    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["replacement"], u64::MAX.to_string());
    assert_eq!(json["totalCount"], 25);
    assert_eq!(json["visibleStart"], 9);
    assert_eq!(json["visibleEnd"], 12);
    assert_eq!(json["head"], 10);
    assert_eq!(json["queueLen"], 5);
    assert_eq!(json["repeat"], "all");
    assert_eq!(json["rows"][0]["position"], 9);
    assert_eq!(json["rows"][1]["position"], 10);
    assert_eq!(
        json["rows"][2],
        serde_json::json!({
            "id": "track",
            "entry": "2",
            "title": "Song",
            "artist": "Artist",
            "album": "",
            "albumId": null,
            "artists": [],
            "artwork": {
                "thumbnails": [[64, "/cache/cover.jpg"]],
                "original": "/files/cover.jpg",
                "size": { "width": 600, "height": 600 },
            },
            "durationMs": 90_000,
            "file": "missing",
            "position": 11
        })
    );
}

#[test]
fn setup_activity_carries_first_sync_progress() {
    assert_eq!(
        serde_json::to_value(SetupActivityDto::from(JoiningViewModel::Syncing {
            received: 27,
            to_receive: 48,
        }))
        .unwrap(),
        serde_json::json!({ "kind": "syncing", "received": 27, "toReceive": 48 })
    );
}

#[test]
fn setup_error_dto_marks_wrong_codes_and_formats_title_and_detail() {
    let wrong = SetupErrorDto::from(
        tape_app::AppError::Pairing(tape_network::pairing::PairingError::WrongCode)
            .onboarding_notice(),
    );
    let json = serde_json::to_value(&wrong).unwrap();
    assert_eq!(json["title"], "Wrong pairing code");
    assert_eq!(json["wrongCode"], true);
    assert!(json["detail"].as_str().unwrap().contains("doesn't match"));

    let unreachable = SetupErrorDto::from(
        tape_app::AppError::Pairing(tape_network::pairing::PairingError::Unreachable(
            "192.168.1.2:41234".parse().unwrap(),
        ))
        .onboarding_notice(),
    );
    let json = serde_json::to_value(&unreachable).unwrap();
    assert_eq!(json["title"], "Couldn't reach the other device");
    assert_eq!(json["wrongCode"], false);
    assert!(json["detail"].as_str().unwrap().contains("Check the code"));
}

#[test]
fn library_info_carries_the_device_platform_and_sync_details() {
    let view = tape_app::LibraryInfoViewModel {
        library_name: "Music".into(),
        device_name: "Phone".into(),
        invitation_code: Some("AAAA-BBBB-CCCC".into()),
        devices_message: Some("Computer joined the library".into()),
        syncing: true,
        devices: vec![
            tape_app::DeviceViewModel {
                platform: Some(tape_app::DevicePlatform::Ios),
                id: "1".into(),
                peer: "phone".into(),
                name: "Phone".into(),
                this_device: true,
                sync: Default::default(),
            },
            tape_app::DeviceViewModel {
                platform: Some(tape_app::DevicePlatform::MacOs),
                id: "2".into(),
                peer: "computer".into(),
                name: "Computer".into(),
                this_device: false,
                sync: tape_app::DeviceSyncViewModel {
                    state: tape_app::SyncState::LastSynced(Some(123456789)),
                    reachability: tape_app::Reachability::Reachable,
                    last_synced_at_ms: Some(123456789),
                },
            },
            tape_app::DeviceViewModel {
                platform: None,
                id: "3".into(),
                peer: "other".into(),
                name: "Other".into(),
                this_device: false,
                sync: tape_app::DeviceSyncViewModel {
                    state: tape_app::SyncState::Error("network error".into()),
                    reachability: tape_app::Reachability::Failing,
                    last_synced_at_ms: None,
                },
            },
        ],
        ..Default::default()
    };
    let json = serde_json::to_value(LibraryInfoDto::try_from(view).unwrap()).unwrap();
    assert_eq!(json["libraryName"], "Music");
    assert_eq!(json["deviceName"], "Phone");
    assert_eq!(json["invitationCode"], "AAAA-BBBB-CCCC");
    assert_eq!(json["devicesMessage"], "Computer joined the library");
    assert_eq!(json["syncing"], true);
    assert_eq!(json["devices"][0]["platform"], "ios");
    assert_eq!(json["devices"][0]["thisDevice"], true);
    assert_eq!(json["devices"][1]["platform"], "macOs");
    assert_eq!(json["devices"][1]["thisDevice"], false);
    assert_eq!(
        json["devices"][1]["sync"],
        serde_json::json!({
            "state": { "kind": "lastSynced", "atMs": 123456789 },
            "reachability": "reachable",
            "canProvideFiles": true,
        })
    );
    assert!(json["devices"][2]["platform"].is_null());
    assert_eq!(
        json["devices"][2]["sync"]["state"],
        serde_json::json!({ "kind": "error", "message": "network error" })
    );
    assert_eq!(json["devices"][2]["sync"]["reachability"], "failing");
}

#[test]
fn downloads_carry_the_running_files_and_the_failures() {
    let downloads = tape_app::DownloadsViewModel {
        active: true,
        remaining: 3,
        remaining_bytes: 30,
        running: vec![tape_app::RunningFile {
            blob: tape_core::BlobId([0; 32]),
            received: 10,
            size: 20,
        }],
        finished: vec![tape_core::BlobId([0; 32])],
        done: 4,
        covers_remaining: 5,
        covers_done: 6,
        auto_download_stopped: Some(4096),
        warning: Some("Automatic downloads are still on".into()),
        failures: vec![tape_app::FailedFile {
            blob: tape_core::BlobId([1; 32]),
            reason: "peer unavailable".into(),
        }],
        ..Default::default()
    };
    let json = serde_json::to_value(DownloadsDto::from(downloads)).unwrap();
    assert_eq!(json["active"], true);
    assert_eq!(json["remainingBytes"], 30);
    assert_eq!(
        json["running"][0]["blob"],
        "blake3:0000000000000000000000000000000000000000000000000000000000000000"
    );
    assert_eq!(json["running"][0]["received"], 10);
    assert_eq!(json["finished"][0], json["running"][0]["blob"]);
    assert_eq!(json["coversRemaining"], 5);
    assert_eq!(json["coversDone"], 6);
    assert_eq!(json["failures"][0]["reason"], "peer unavailable");
    assert_eq!(json["autoDownloadStopped"], 4096);
    assert_eq!(json["warning"], "Automatic downloads are still on");
}

#[test]
fn rows_say_where_their_file_is_with_the_desktop_vocabulary() {
    use crate::dto::FileStatusDto;
    let cases = [
        (tape_app::FileStatus::Local("/files/a.wav".into()), "local"),
        (tape_app::FileStatus::Downloading, "downloading"),
        (tape_app::FileStatus::Failed("cut".into()), "failed"),
        (tape_app::FileStatus::Remote, "remote"),
        (tape_app::FileStatus::Missing, "missing"),
    ];
    for (file, expected) in cases {
        assert_eq!(
            serde_json::to_value(FileStatusDto::from(&file)).unwrap(),
            expected
        );
    }
    let row = crate::dto::TrackRowDto::from(tape_app::TrackRowViewModel {
        id: tape_core::TrackId("t".into()),
        title: "Song".into(),
        artist: String::new(),
        artist_line: String::new(),
        artist_id: None,
        artists: Vec::new(),
        album: None,
        album_id: None,
        track_number: None,
        disc_number: None,
        year: None,
        artwork: None,
        duration_ms: None,
        listen_count: 0,
        rating: None,
        size_bytes: None,
        blob: Some(tape_core::BlobId([2; 32])),
        file: tape_app::FileStatus::Failed("Laptop did not answer".into()),
        reported_on: vec![tape_app::FileHolder {
            device_id: "1".into(),
            name: "Laptop".into(),
        }],
    });
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["file"], "failed");
    assert_eq!(json["failure"], "Laptop did not answer");
    assert_eq!(
        json["blob"],
        "blake3:0202020202020202020202020202020202020202020202020202020202020202"
    );
    assert_eq!(json["reportedOn"][0], "1");
}

#[test]
fn library_header_carries_full_listing_totals_without_loaded_rows() {
    let view = tape_app::CatalogViewModel::Tracks(tape_app::TracksViewModel {
        window: tape_app::ListingWindow {
            metadata: tape_app::ListingMetadata {
                request: tape_app::RequestType::FullLibrary(tape_app::GroupBy::Track),
                local_only: true,
                total_count: 400,
                totals: tape_app::ListingTotals {
                    duration_seconds: 12345,
                    downloaded_bytes: 987654321,
                },
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    });
    let json = serde_json::to_value(LibraryViewDto::new(view, true).unwrap()).unwrap();
    assert_eq!(json["header"]["durationSeconds"], 12345);
    assert_eq!(json["header"]["downloadedBytes"], 987654321);
    assert_eq!(json["data"]["totalCount"], 400);
    assert_eq!(json["data"]["rows"], serde_json::json!([]));
    assert_eq!(json["localOnly"], true);
}

#[test]
fn library_view_names_the_tags_its_listing_was_read_under() {
    let listing = |tags: Option<Vec<tape_core::TagId>>| {
        let request = match tags {
            Some(ids) => tape_app::RequestType::TagView(tape_app::TagSelection::new(ids)),
            None => tape_app::RequestType::FullLibrary(tape_app::GroupBy::Track),
        };
        let view = tape_app::CatalogViewModel::Tracks(tape_app::TracksViewModel {
            window: tape_app::ListingWindow {
                metadata: tape_app::ListingMetadata {
                    request,
                    local_only: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        });
        serde_json::to_value(LibraryViewDto::new(view, false).unwrap()).unwrap()
    };
    assert_eq!(listing(None)["listingTags"], serde_json::Value::Null);
    assert_eq!(
        listing(Some(Vec::new()))["listingTags"],
        serde_json::json!([])
    );
    assert_eq!(
        listing(Some(vec![tape_core::TagId("a".into())]))["listingTags"],
        serde_json::json!(["a"])
    );
    // Scroll key distinguishes all-tracks from untagged tracks.
    assert_ne!(
        listing(None)["scrollKey"],
        listing(Some(Vec::new()))["scrollKey"]
    );
}

#[test]
fn removal_plans_count_the_files_an_automatic_download_tag_keeps() {
    let plan = crate::dto::RemovalPlanDto::from(tape_app::RemovalPlan {
        scope_tracks: 5,
        local_tracks: 5,
        tracks: 2,
        bytes: 4096,
        last_copies: 1,
        auto_kept: 3,
        playing: Some(tape_core::TrackId("t".into())),
    });
    assert_eq!(
        serde_json::to_value(plan).unwrap(),
        serde_json::json!({
            "tracks": 2,
            "bytes": 4096,
            "lastCopies": 1,
            "scopeTracks": 5,
            "autoKept": 3,
            "playing": "t",
        })
    );
}

#[test]
fn notification_settings_dto_omits_now_playing_on_mobile() {
    let dto = NotificationSettingsDto::new(
        &StatusViewModel {
            notification_permission: tape_app::NotificationPermission::Granted,
            notification_permission_pending: false,
            ..Default::default()
        },
        NotificationPreferences {
            download_errors: true,
            now_playing: false,
        },
    );
    assert_eq!(
        serde_json::to_value(dto).unwrap(),
        serde_json::json!({
            "permission": "granted",
            "pending": false,
            "downloadErrors": true,
        })
    );
}
