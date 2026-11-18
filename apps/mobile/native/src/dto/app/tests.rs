use super::*;

#[test]
fn the_app_opening_is_a_state_of_its_own() {
    let json = serde_json::to_value(AppStateDto::try_from(StateView::Loading).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({ "state": "loading" }));
}

#[test]
fn downloads_carry_the_running_files_and_the_failures() {
    let downloads = tape_app::DownloadsViewModel {
        active: true,
        remaining: 3,
        remaining_bytes: 30,
        running: vec![tape_app::RunningFile {
            blob: tape_core::BlobId([0; 32]),
            title: "Song".into(),
            received: 10,
            size: 20,
        }],
        done: 4,
        failures: vec![tape_app::FailedFile {
            blob: tape_core::BlobId([1; 32]),
            title: "Other".into(),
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
    assert_eq!(json["failures"][0]["title"], "Other");
    assert_eq!(json["failures"][0]["reason"], "peer unavailable");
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
        album: None,
        track_number: None,
        disc_number: None,
        year: None,
        artwork_path: None,
        duration_ms: None,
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
    let json = serde_json::to_value(LibraryViewDto::try_from(view).unwrap()).unwrap();
    assert_eq!(json["header"]["durationSeconds"], 12345);
    assert_eq!(json["header"]["downloadedBytes"], 987654321);
    assert_eq!(json["data"]["totalCount"], 400);
    assert_eq!(json["data"]["rows"], serde_json::json!([]));
}
