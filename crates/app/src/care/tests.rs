use super::*;
fn track(id: u64, title: &str, artist: &str, duration: Option<u32>, blob: u8) -> Track {
    Track {
        id: tape_core::TrackId(format!("0000000000000001-{id}")),
        blob_id: tape_core::BlobId([blob; 32]),
        size_bytes: 100,
        duration_seconds: duration,
        title: title.into(),
        artist_id: tape_core::ArtistId(artist.into()),
        artist: artist.into(),
        album_id: tape_core::AlbumId(format!("{artist}\0album")),
        album: None,
        album_artist: None,
        artist_sort_name: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: None,
        cover_art: None,
        cover_art_size_bytes: None,
        listen_count: 0,
    }
}
#[test]
fn exact_duplicates_ignore_metadata_and_missing_duration_is_not_evidence() {
    let ts = vec![
        track(1, "A", "X", None, 1),
        track(2, "Different", "Y", None, 1),
        track(3, "A", "X", None, 2),
    ];
    let report = scan(&ts);
    let duplicates: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Duplicates)
        .collect();
    assert_eq!(duplicates.len(), 1);
    assert!(duplicates[0].exact);
    assert_eq!(duplicates[0].tracks.len(), 2);
}
#[test]
fn duration_windows_do_not_chain_and_never_join_live_versions() {
    let ts = vec![
        track(1, "A", "X", Some(100), 1),
        track(2, "a", "x", Some(102), 2),
        track(3, "A", "X", Some(104), 3),
        track(4, "A (Live)", "X", Some(101), 4),
    ];
    let report = scan(&ts);
    let duplicates: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Duplicates)
        .collect();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].tracks.len(), 2);
    assert!(!duplicates[0].exact);
}
#[test]
fn title_rules_preserve_current_values_for_cas_and_do_not_override_number() {
    let mut t = track(1, "X - 01 Song", "X", Some(100), 1);
    let report = scan(&[t.clone()]);
    let f = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::CheckInfo)
        .unwrap();
    assert_eq!(f.changes.len(), 2);
    assert_eq!(f.changes[0].before, Some(V::Title(t.title.clone())));
    assert_eq!(f.changes[0].after, Some(V::Title("Song".into())));
    t.title = "01 Song".into();
    t.track_number = Some(3);
    assert!(
        !scan(&[t])
            .findings
            .iter()
            .any(|f| f.kind == FindingKind::CheckInfo)
    );
}
#[test]
fn credits_flag_a_split_compilation_but_not_albums_that_share_a_name() {
    let on = |id, artist, number, year| {
        let mut t = track(id, &format!("Song {id}"), artist, None, id as u8);
        t.album = Some("Greatest Hits".into());
        t.track_number = Some(number);
        t.year = Some(year);
        t
    };
    let credits = |ts: &[Track]| {
        scan(ts)
            .findings
            .into_iter()
            .filter(|f| f.key.starts_with("credits:"))
            .count()
    };
    // One compilation, no album artist: one album per artist in the catalog.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 2, 1990)]), 1);
    // Two artists' own "Greatest Hits": both have a track 1.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 1, 1990)]), 0);
    // Or they came out in different years.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 2, 2001)]), 0);
}
