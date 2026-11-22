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

#[test]
fn sort_names_span_albums_and_only_fill_missing_credit_fields() {
    let mut first = track(1, "A", "Nina Simone", None, 1);
    first.album_artist = Some("Nina Simone".into());
    first.album_artist_sort_name = Some("Simone, Nina".into());
    let mut second = track(2, "B", "Another Singer", None, 2);
    second.album_artist = Some("Nina Simone".into());
    let report = scan(&[first.clone(), second.clone()]);
    let finding = report
        .findings
        .iter()
        .find(|finding| {
            finding.kind == FindingKind::ArtistNames && finding.subject == "Nina Simone"
        })
        .unwrap();
    let edits: Vec<_> = finding
        .changes
        .iter()
        .filter(|edit| edit.before != edit.after)
        .collect();
    assert_eq!(finding.tracks.len(), 2);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].track, first.id);
    assert_eq!(
        edits[0].after,
        Some(V::ArtistSortName("Simone, Nina".into()))
    );
    assert_eq!(edits[1].track, second.id);
    assert_eq!(
        edits[1].after,
        Some(V::AlbumArtistSortName("Simone, Nina".into()))
    );
}

#[test]
fn shared_title_phrase_and_numbers_are_reviewed_per_track() {
    let mut first = track(1, "01 – Été [Radio Session]", "Band", None, 1);
    let mut second = track(2, "Hiver [RADIO  SESSION] - 02", "Band", None, 2);
    first.album = Some("Seasons".into());
    second.album = first.album.clone();
    second.track_number = Some(2);
    let report = scan(&[first, second]);
    let findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::CheckInfo)
        .collect();
    assert_eq!(findings.len(), 2);
    let titles: Vec<_> = findings
        .iter()
        .flat_map(|f| &f.changes)
        .filter_map(|edit| match &edit.after {
            Some(V::Title(title)) => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Été", "Hiver"]);
    assert!(
        findings[0]
            .changes
            .iter()
            .any(|edit| edit.before.is_none() && edit.after == Some(V::TrackNumber(1)))
    );
    assert!(
        findings[1]
            .changes
            .iter()
            .any(|edit| edit.before == Some(V::TrackNumber(2)) && edit.after == edit.before)
    );
}

#[test]
fn identical_titles_and_partial_words_do_not_create_shared_suggestions() {
    for (a, b, album) in [
        ("Blue Moon", "Blue Moon", "Seasons"),
        ("Moonlight", "Moonrise", "Moon"),
    ] {
        let mut first = track(1, a, "Band", None, 1);
        let mut second = track(2, b, "Band", None, 2);
        first.album = Some(album.into());
        second.album = first.album.clone();
        assert!(
            scan(&[first, second])
                .findings
                .iter()
                .all(|f| f.kind != FindingKind::CheckInfo)
        );
    }
}

#[test]
fn number_patterns_preserve_existing_positions() {
    let mut first = track(1, "01_Hello", "Band", None, 1);
    let mut second = track(2, "02. Goodbye", "Band", None, 2);
    first.album = Some("Greetings".into());
    second.album = first.album.clone();
    first.track_number = Some(1);
    second.track_number = Some(2);

    let report = scan(&[first, second]);
    let writes: Vec<_> = report
        .findings
        .iter()
        .flat_map(|f| &f.changes)
        .filter(|edit| edit.before != edit.after)
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].after, Some(V::Title("Hello".into())));
    assert_eq!(writes[1].after, Some(V::Title("Goodbye".into())));
}

#[test]
fn album_credit_can_be_removed_from_different_title_positions() {
    let mut first = track(1, "Sunrise – Seasons – Live", "Band", None, 1);
    let mut second = track(2, "Seasons: Sunset", "Band", None, 2);
    first.album = Some("Seasons".into());
    second.album = first.album.clone();

    let report = scan(&[first, second]);
    let titles: Vec<_> = report
        .findings
        .iter()
        .flat_map(|f| &f.changes)
        .filter_map(|edit| match &edit.after {
            Some(V::Title(title)) => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Sunrise – Live", "Sunset"]);
}

#[test]
fn a_number_that_belongs_to_the_album_credit_is_not_a_track_position() {
    let mut first = track(1, "4 Seasons - Winter", "Band", None, 1);
    let mut second = track(2, "4 Seasons - Spring", "Band", None, 2);
    first.album = Some("4 Seasons".into());
    second.album = first.album.clone();
    let report = scan(&[first, second]);
    let edits: Vec<_> = report.findings.iter().flat_map(|f| &f.changes).collect();
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].after, Some(V::Title("Winter".into())));
    assert_eq!(edits[1].after, Some(V::Title("Spring".into())));
}

#[test]
fn missing_album_year_finding_targets_only_undated_tracks() {
    let mut first = track(1, "A", "Band", None, 1);
    let mut second = track(2, "B", "Band", None, 2);
    first.album = Some("Album".into());
    second.album = first.album.clone();
    second.year = Some(1999);
    let missing_id = first.id.clone();
    let report = scan(&[first, second]);
    let finding = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::MissingYear)
        .unwrap();
    assert_eq!(finding.tracks, [missing_id]);
}

#[test]
fn missing_track_number_finding_targets_only_unnumbered_tracks() {
    let mut first = track(1, "Angel", "Massive Attack", None, 1);
    let mut second = track(2, "Teardrop", "Massive Attack", None, 2);
    first.album = Some("Mezzanine".into());
    second.album = first.album.clone();
    second.track_number = Some(3);
    let missing_id = first.id.clone();
    let report = scan(&[first, second]);
    let finding = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::MissingTrackNumber)
        .unwrap();
    assert_eq!(finding.tracks, [missing_id]);
}

#[test]
fn leaves_title_tracks_versions_and_composition_names_intact() {
    for (album, titles) in [
        (
            "Purple Rain",
            ["Purple Rain - 2015 Remaster", "Let's Go Crazy"],
        ),
        ("Song", ["Song - Radio Edit", "Song - Extended Mix"]),
        (
            "Suites",
            [
                "Cello Suite No. 1 in G Major",
                "Cello Suite No. 2 in D Minor",
            ],
        ),
        ("Record", ["99 Problems", "20 Questions"]),
    ] {
        let tracks: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(n, title)| {
                let mut t = track(n as u64, title, "Band", None, n as u8);
                t.album = Some(album.into());
                t
            })
            .collect();
        assert!(
            scan(&tracks)
                .findings
                .iter()
                .all(|f| f.kind != FindingKind::CheckInfo),
            "{album}"
        );
    }
}
