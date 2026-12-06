use super::*;

#[test]
fn a_download_that_does_not_fit_is_refused() {
    let plan = |free| DownloadPlan {
        tracks: 2,
        bytes: 100,
        sources: Vec::new(),
        free_bytes: free,
    };
    assert!(fits(&plan(Some(100))));
    assert!(!fits(&plan(Some(99))));
    assert!(fits(&plan(None)));
}

fn downloads() -> DownloadsViewModel {
    DownloadsViewModel {
        active: true,
        ..DownloadsViewModel::default()
    }
}

#[test]
fn the_button_shows_the_tracks_then_the_covers() {
    let mut view = downloads();
    view.remaining = 2;
    view.remaining_bytes = 100;
    view.covers_remaining = 3;
    assert_eq!(Summary::of(&view).button, ButtonRing::Starting);

    view.running = vec![tape_app::RunningFile {
        blob: tape_core::BlobId([1; 32]),
        received: 25,
        size: 50,
    }];
    let summary = Summary::of(&view);
    assert_eq!(summary.button, ButtonRing::Tracks);
    assert_eq!(summary.tracks_progress, 0.25);
    assert_eq!(summary.bytes_left, 75);

    let mut view = downloads();
    view.covers_remaining = 1;
    view.covers_done = 3;
    let summary = Summary::of(&view);
    assert_eq!(summary.button, ButtonRing::Covers);
    assert_eq!(summary.covers_progress, 0.75);

    assert_eq!(Summary::of(&downloads()).button, ButtonRing::Idle);
}

#[test]
fn a_paused_download_is_not_starting() {
    let mut view = downloads();
    view.remaining = 1;
    view.remaining_bytes = 10;
    view.paused = Some("full".to_owned());
    let summary = Summary::of(&view);
    assert!(summary.paused);
    assert!(!summary.starting);
    assert_eq!(summary.button, ButtonRing::Tracks);
}

#[test]
fn time_left_reads_roughly() {
    assert_eq!(time_left(10, 1_000), "<1 min");
    assert_eq!(time_left(61_000, 1_000), "~2 min");
    assert_eq!(time_left(3_600_000, 1_000), "~1 h");
    assert_eq!(time_left(4_800_000, 1_000), "~1 h 20 min");
    assert_eq!(time_left(100, 0), "~2 min");
}
