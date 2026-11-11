use super::*;

#[test]
fn one_track_alone_is_its_own_scope() {
    let id = |text: &str| TrackId(text.to_owned());
    assert_eq!(tracks_scope(&[id("a")]), DownloadScope::Track(id("a")));
    assert_eq!(
        tracks_scope(&[id("a"), id("b")]),
        DownloadScope::Tracks(vec![id("a"), id("b")])
    );
}

#[test]
fn the_entries_count_and_weigh_the_tracks() {
    assert_eq!(download_entry(None), ("Download".to_owned(), false));
    let plan = DownloadPlan {
        tracks: 2,
        bytes: 9_100_000,
        free_bytes: None,
    };
    assert_eq!(
        download_entry(Some(&plan)),
        ("Download 2 tracks · 9.1 MB".to_owned(), true)
    );
    let nothing = RemovalPlan::default();
    assert_eq!(
        removal_entry(Some(&nothing)),
        ("Remove from this device".to_owned(), false)
    );
    let removal = RemovalPlan {
        tracks: 3,
        ..RemovalPlan::default()
    };
    assert_eq!(
        removal_entry(Some(&removal)),
        ("Remove from this device (3)".to_owned(), true)
    );
}
