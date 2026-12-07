use super::*;
use tape_app::{DeviceSyncViewModel, FileHolder, RunningFile, SyncProblem, SyncProgressViewModel};
use tape_core::{BlobId, TrackId};

fn track(file: TrackFile, holders: &[(&str, &str)]) -> TrackRowViewModel {
    TrackRowViewModel {
        id: TrackId("t".to_owned()),
        title: String::new(),
        artist: String::new(),
        artist_id: None,
        album: None,
        album_id: None,
        track_number: None,
        disc_number: None,
        year: None,
        artwork: None,
        duration_ms: None,
        listen_count: 0,
        blob: Some(BlobId([1; 32])),
        file,
        reported_on: holders
            .iter()
            .map(|(id, name)| FileHolder {
                device_id: (*id).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

fn device(id: &str, name: &str, sync: DeviceSyncViewModel) -> DeviceViewModel {
    DeviceViewModel {
        platform: None,
        id: id.to_owned(),
        peer: format!("peer-{id}"),
        name: name.to_owned(),
        this_device: false,
        sync,
    }
}

fn synced() -> DeviceSyncViewModel {
    DeviceSyncViewModel {
        last_synced_at_ms: Some(1),
        reachable: true,
        ..Default::default()
    }
}

fn with_problem(problem: SyncProblem) -> DeviceSyncViewModel {
    let reachable = matches!(problem, SyncProblem::ClockAhead);
    DeviceSyncViewModel {
        last_synced_at_ms: Some(1),
        reachable,
        problem: Some(problem),
        ..Default::default()
    }
}

fn unavailable(holders: &[&str]) -> FileStatus {
    FileStatus::Unavailable {
        holders: holders.iter().map(|name| (*name).to_owned()).collect(),
    }
}

fn status(track: &TrackRowViewModel, devices: &[DeviceViewModel]) -> FileStatus {
    file_status(track, devices, &DownloadsViewModel::default())
}

fn status_while_running(track: &TrackRowViewModel, running: &[RunningFile]) -> FileStatus {
    let downloads = DownloadsViewModel {
        running: running.to_vec(),
        ..Default::default()
    };
    file_status(track, &[], &downloads)
}

#[test]
fn a_local_file_is_local_whatever_the_holders() {
    let local = TrackFile::Local(std::path::PathBuf::from("/a.mp3"));
    let track = track(local, &[("1", "Laptop")]);
    let devices = [device("1", "Laptop", synced())];
    assert_eq!(status(&track, &devices), FileStatus::Local);
}

#[test]
fn a_remote_file_nobody_reported_is_unavailable() {
    let track = track(TrackFile::Remote, &[]);
    assert_eq!(status(&track, &[]), unavailable(&[]));
}

#[test]
fn only_the_reachable_holders_are_listed() {
    let track = track(TrackFile::Remote, &[("1", "Laptop"), ("2", "Phone")]);
    let devices = [
        device("1", "Laptop", synced()),
        device("2", "Phone", with_problem(SyncProblem::Unreachable)),
    ];
    assert_eq!(
        status(&track, &devices),
        FileStatus::Downloadable {
            from: vec!["Laptop".to_owned()]
        }
    );
}

#[test]
fn holders_that_cannot_provide_the_file_keep_their_names() {
    let cannot = [
        with_problem(SyncProblem::Unreachable),
        with_problem(SyncProblem::LibraryNotOpen),
        with_problem(SyncProblem::Interrupted),
        with_problem(SyncProblem::Failed("boom".to_owned())),
        DeviceSyncViewModel::default(),
        DeviceSyncViewModel {
            progress: Some(SyncProgressViewModel::default()),
            ..Default::default()
        },
    ];
    let track = track(TrackFile::Remote, &[("1", "Laptop")]);
    for sync in cannot {
        let devices = [device("1", "Laptop", sync.clone())];
        assert_eq!(
            status(&track, &devices),
            unavailable(&["Laptop"]),
            "{sync:?}"
        );
    }
    // A holder that is no longer a member.
    assert_eq!(status(&track, &[]), unavailable(&["Laptop"]));
}

#[test]
fn a_clock_ahead_still_comes_from_a_connection() {
    let track = track(TrackFile::Remote, &[("1", "Laptop")]);
    let devices = [device("1", "Laptop", with_problem(SyncProblem::ClockAhead))];
    assert_eq!(
        status(&track, &devices),
        FileStatus::Downloadable {
            from: vec!["Laptop".to_owned()]
        }
    );
}

#[test]
fn holders_are_matched_by_id_not_by_name() {
    let track = track(TrackFile::Remote, &[("1", "iPhone"), ("2", "iPhone")]);
    let devices = [
        device("1", "iPhone", with_problem(SyncProblem::Unreachable)),
        device("2", "iPhone", synced()),
    ];
    assert_eq!(
        status(&track, &devices),
        FileStatus::Downloadable {
            from: vec!["iPhone".to_owned()]
        }
    );
}

#[test]
fn a_missing_file_is_missing_even_with_a_reachable_holder() {
    let track = track(TrackFile::Missing, &[("1", "Laptop")]);
    let devices = [device("1", "Laptop", synced())];
    assert_eq!(
        status(&track, &devices),
        FileStatus::Missing {
            holders: vec!["Laptop".to_owned()]
        }
    );
}

#[test]
fn a_pending_download_shows_pending_status_and_tooltip() {
    let track = track(TrackFile::Pending, &[]);
    assert_eq!(status(&track, &[]), FileStatus::Pending);
    let (title, lines) = tooltip_text(&FileStatus::Pending);
    assert_eq!(title, "Starting download");
    assert_eq!(lines, ["Click to cancel"]);
}

#[test]
fn a_download_shows_its_bytes_once_it_runs() {
    let track = track(TrackFile::Downloading, &[]);
    assert_eq!(status(&track, &[]), FileStatus::Downloading { bytes: None });
    let zero_received = [RunningFile {
        blob: BlobId([1; 32]),
        received: 0,
        size: 120,
    }];
    assert_eq!(
        status_while_running(&track, &zero_received),
        FileStatus::Downloading { bytes: None }
    );
    let running = [
        RunningFile {
            blob: BlobId([2; 32]),
            received: 1,
            size: 2,
        },
        RunningFile {
            blob: BlobId([1; 32]),
            received: 30,
            size: 120,
        },
    ];
    assert_eq!(
        status_while_running(&track, &running),
        FileStatus::Downloading {
            bytes: Some((30, 120))
        }
    );
    assert_eq!(fraction(30, 120), 0.25);
    assert_eq!(fraction(5, 0), 0.0);
    let finished = DownloadsViewModel {
        finished: vec![BlobId([1; 32])],
        ..Default::default()
    };
    assert_eq!(file_status(&track, &[], &finished), FileStatus::Downloaded);
}

#[test]
fn only_a_download_seen_completing_is_animated() {
    let (one, two) = (Some(BlobId([1; 32])), Some(BlobId([2; 32])));
    let mut seen = SeenFile::default();
    assert!(!seen.see(one, true, false), "here when first shown");
    assert!(!seen.see(one, false, true));
    assert!(!seen.see(two, true, false), "the row shows another file");
    assert!(!seen.see(two, false, true));
    assert!(seen.see(two, true, false));
    assert!(seen.see(two, true, false), "until the row shows otherwise");
    assert!(!seen.see(two, false, false));
    assert!(!seen.see(two, true, false), "not downloaded just before");
}

#[test]
fn a_failed_download_keeps_its_reason() {
    let track = track(TrackFile::Failed("Laptop did not answer".to_owned()), &[]);
    let failed = status(&track, &[]);
    assert_eq!(
        failed,
        FileStatus::Failed {
            reason: "Laptop did not answer".to_owned()
        }
    );
    let (title, lines) = tooltip_text(&failed);
    assert_eq!(title, "Download failed");
    assert_eq!(lines, ["Laptop did not answer", "Click to retry"]);
}

#[test]
fn the_tooltip_has_a_title_and_one_line_per_name() {
    let missing = FileStatus::Missing {
        holders: vec!["Laptop".to_owned()],
    };
    let (title, lines) = tooltip_text(&missing);
    assert_eq!(title, "This file is gone from this device");
    assert_eq!(lines, ["Also on", "Laptop", "Click to download it again"]);
    let (title, lines) = tooltip_text(&unavailable(&[]));
    assert_eq!(title, "No device has reported this file");
    assert!(lines.is_empty());
}

#[test]
fn the_tooltip_says_what_a_click_does() {
    let (title, lines) = tooltip_text(&FileStatus::Local);
    assert_eq!(title, "On this device");
    assert_eq!(lines, ["Click to remove from this device"]);
    let from = vec!["Laptop".to_owned(), "Tablet".to_owned()];
    let (title, lines) = tooltip_text(&FileStatus::Downloadable { from });
    assert_eq!(title, "Available from");
    assert_eq!(lines, ["Laptop", "Tablet", "Click to download"]);
    let (title, lines) = tooltip_text(&FileStatus::Downloading {
        bytes: Some((1_500_000, 6_000_000)),
    });
    assert_eq!(title, "Downloading");
    assert_eq!(lines, ["1.5 MB of 6.0 MB", "Click to cancel"]);
}
